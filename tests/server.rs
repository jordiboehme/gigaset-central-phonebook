//! Requests against the whole server, without a network.

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime};

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode};
use http_body_util::BodyExt;
use phonebook::{Login, Store, router};
use serde_json::{Value, json};
use tempfile::TempDir;
use tower::ServiceExt;

struct Server {
    dir: TempDir,
    app: Router,
}

struct Answer {
    status: StatusCode,
    headers: HeaderMap,
    body: String,
}

impl Answer {
    fn json(&self) -> Value {
        serde_json::from_str(&self.body).expect("a JSON answer")
    }

    fn header(&self, name: &str) -> &str {
        self.headers[name].to_str().unwrap()
    }
}

fn contact(fields: Value) -> Value {
    let mut contact = json!({
        "surname": "", "name": "", "office1": "", "office2": "",
        "mobile1": "", "mobile2": "", "home1": "", "home2": "",
    });
    let all = contact.as_object_mut().unwrap();
    all.extend(fields.as_object().unwrap().clone());
    contact
}

impl Server {
    fn new() -> Self {
        Self::with_login(None)
    }

    fn with_login(login: Option<Login>) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let app = router(Arc::new(Store::new(dir.path().to_owned())), login);
        Self { dir, app }
    }

    fn write(&self, name: &str, content: impl ToString) {
        fs::write(self.dir.path().join(name), content.to_string()).unwrap();
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.dir.path().join(name)).unwrap()
    }

    fn exists(&self, name: &str) -> bool {
        self.dir.path().join(name).exists()
    }

    fn entries(&self) -> Vec<Value> {
        let phonebook: Value = serde_json::from_str(&self.read("phonebook.json")).unwrap();
        phonebook["entries"].as_array().unwrap().clone()
    }

    fn surnames(&self) -> Vec<String> {
        let entries = self.entries();
        let names = entries
            .iter()
            .map(|entry| entry["surname"].as_str().unwrap().to_owned());
        names.collect()
    }

    async fn request(&self, request: Request<Body>) -> Answer {
        let response = self.app.clone().oneshot(request).await.unwrap();
        let (parts, body) = response.into_parts();
        let body = body.collect().await.unwrap().to_bytes();
        Answer {
            status: parts.status,
            headers: parts.headers,
            body: String::from_utf8_lossy(&body).into_owned(),
        }
    }

    async fn get(&self, url: &str) -> Answer {
        self.get_with(url, &[]).await
    }

    async fn get_with(&self, url: &str, headers: &[(&str, &str)]) -> Answer {
        let mut request = Request::get(url);
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        self.request(request.body(Body::empty()).unwrap()).await
    }

    async fn send(&self, method: &str, url: &str, body: impl ToString) -> Answer {
        let request = Request::builder()
            .method(method)
            .uri(url)
            .header("Content-Type", "application/json");
        self.request(request.body(body.to_string().into()).unwrap())
            .await
    }

    async fn upload(&self, url: &str, field: &str, content: &[u8]) -> Answer {
        let mut body = format!(
            "--XX\r\nContent-Disposition: form-data; name=\"{field}\"; filename=\"a.json\"\r\n\r\n"
        )
        .into_bytes();
        body.extend_from_slice(content);
        body.extend_from_slice(b"\r\n--XX--\r\n");
        let request = Request::post(url).header("Content-Type", "multipart/form-data; boundary=XX");
        self.request(request.body(body.into()).unwrap()).await
    }
}

// --- contacts and phonebook.xml ---

#[tokio::test]
async fn an_empty_phonebook_is_valid() {
    let answer = Server::new().get("/phonebook.xml").await;
    assert_eq!(answer.status, 200);
    assert_eq!(
        answer.header("content-type"),
        "application/xml; charset=utf-8"
    );
    assert!(
        answer
            .body
            .contains("<!DOCTYPE LocalDirectory>\n<list>\n</list>")
    );
}

#[tokio::test]
async fn contacts_can_be_added_changed_and_deleted() {
    let server = Server::new();
    let new = json!({"surname": "Müller", "name": "H&M", "home1": 30123, "unknown": 1});
    let created = server.send("POST", "/api/entries", new).await;
    assert_eq!(created.status, 201);
    let created = created.json();
    assert_eq!(created["home1"], "30123");
    assert_eq!(created.get("unknown"), None);
    let xml = server.get("/phonebook.xml").await.body;
    assert!(xml.contains("surname=\"Müller\" name=\"H&amp;M\""));

    let url = format!("/api/entries/{}", created["id"].as_str().unwrap());
    let updated = server
        .send("PUT", &url, json!({"home1": "030999"}))
        .await
        .json();
    assert_eq!(
        (&updated["home1"], &updated["surname"]),
        (&json!("030999"), &json!("Müller"))
    );
    assert_eq!(server.send("DELETE", &url, "").await.status, 204);
    assert_eq!(server.send("DELETE", &url, "").await.status, 404);
    assert_eq!(server.send("PUT", &url, "{}").await.status, 404);
    assert_eq!(server.get("/api/entries").await.json(), json!([]));
}

#[tokio::test]
async fn searches_contacts() {
    let server = Server::new();
    let entries = [
        contact(json!({"surname": "Ärzte"})),
        contact(json!({"home1": "0301"})),
    ];
    server.write("phonebook.json", json!({ "entries": entries }));
    for (search, count) in [
        ("%C3%A4rz", 1),
        ("301", 1),
        ("x", 0),
        ("", 2),
        ("301&search=x", 1),
    ] {
        let found = server
            .get(&format!("/api/entries?search={search}"))
            .await
            .json();
        assert_eq!(found.as_array().unwrap().len(), count, "{search}");
    }
}

#[tokio::test]
async fn fields_must_be_text_or_numbers() {
    let server = Server::new();
    for bad in [
        json!({"surname": {"a": 1}}),
        json!({"home1": ["1"]}),
        json!({"name": true}),
        json!([]),
    ] {
        let answer = server.send("POST", "/api/entries", bad).await;
        assert_eq!(answer.status, 400);
        assert!(answer.json()["error"].is_string());
    }
    assert!(!server.exists("phonebook.json"));
}

#[tokio::test]
async fn old_files_with_wrong_types_still_reach_the_phones() {
    let server = Server::new();
    server.write(
        "phonebook.json",
        r#"{"other": 1, "entries": [{"id": "1", "surname": "Old\ud83d", "home1": 55, "note": "x"}, null]}"#,
    );
    let answer = server.get("/phonebook.xml").await;
    assert!(answer.body.contains("surname=\"Old\""));
    assert!(answer.body.contains("home1=\"55\""));
    // Unknown fields stay in the file
    server
        .send("PUT", "/api/entries/1", json!({"name": "N"}))
        .await;
    assert!(server.read("phonebook.json").contains("\"other\": 1"));
    assert_eq!(server.entries()[0]["note"], "x");
}

#[tokio::test]
async fn parallel_changes_are_all_saved() {
    let server = Arc::new(Server::new());
    let tasks: Vec<_> = (0..20)
        .map(|number| {
            let server = server.clone();
            tokio::spawn(async move {
                server
                    .send("POST", "/api/entries", json!({"surname": number}))
                    .await
                    .status
            })
        })
        .collect();
    for task in tasks {
        assert_eq!(task.await.unwrap(), 201);
    }
    assert_eq!(server.entries().len(), 20);
}

#[tokio::test]
async fn phones_load_the_phonebook_only_after_a_change() {
    let server = Server::new();
    server
        .send("POST", "/api/entries", json!({"surname": "A"}))
        .await;
    let first = server.get("/phonebook.xml").await;
    let (etag, modified) = (first.header("etag"), first.header("last-modified"));
    let future = httpdate::fmt_http_date(SystemTime::now() + Duration::from_secs(60));
    let weak = format!("\"x\", W/{etag}");
    for (headers, status) in [
        (vec![("If-None-Match", etag)], 304),
        (vec![("If-None-Match", weak.as_str())], 304),
        (vec![("If-Modified-Since", modified)], 304),
        (
            vec![("If-None-Match", "\"old\""), ("If-Modified-Since", &future)],
            200,
        ),
        (
            vec![("If-Modified-Since", "Thu, 01 Jan 2026 00:00:00 GMT")],
            200,
        ),
    ] {
        assert_eq!(
            server.get_with("/phonebook.xml", &headers).await.status,
            status,
            "{headers:?}"
        );
    }
}

#[tokio::test]
async fn a_restored_file_gets_a_new_date() {
    let server = Server::new();
    server.write(
        "timestamps.json",
        json!({"phonebookModified": 1000, "gigasetRefreshed": null}),
    );
    server.write("phonebook.json", json!({"entries": []}));
    let answer = server.get("/phonebook.xml").await;
    let modified = httpdate::parse_http_date(answer.header("last-modified")).unwrap();
    assert!(modified.elapsed().unwrap() < Duration::from_secs(60));
}

// --- requests ---

#[tokio::test]
async fn bad_requests_get_a_json_error() {
    let server = Server::new();
    for (method, url, body) in [
        ("POST", "/api/entries", "{bad"),
        ("DELETE", "/api/entries", ""),
        ("POST", "/api/import-confirm", ""),
        ("POST", "/api/import", ""),
    ] {
        let answer = server.send(method, url, body).await;
        assert_eq!(answer.status, 400, "{method} {url}");
        assert!(answer.json()["error"].is_string());
    }
    for (method, url) in [
        ("GET", "/nothing"),
        ("PATCH", "/api/entries"),
        ("POST", "/"),
    ] {
        let answer = server.send(method, url, "").await;
        assert_eq!(
            (answer.status.as_u16(), answer.json()),
            (404, json!({"error": "Not Found"}))
        );
    }
}

#[tokio::test]
async fn too_large_requests_are_refused() {
    let server = Server::new();
    let large = vec![b' '; 21 * 1024 * 1024];
    let answer = server.upload("/api/import-json", "file", &large).await;
    assert_eq!(answer.status, 413);
    assert_eq!(answer.json()["error"], "Upload rejected: File too large");
    let answer = server
        .send("POST", "/api/entries", String::from_utf8(large).unwrap())
        .await;
    assert_eq!(answer.status, 413);
}

#[tokio::test]
async fn the_login_protects_everything_but_the_phonebook() {
    let login = Login {
        user: "admin".into(),
        password: "se:cr:et".into(),
    };
    let server = Server::with_login(Some(login));
    for url in [
        "/",
        "/api/entries",
        "/js/main.js",
        "/nothing",
        "/PHONEBOOK.xml/../api/entries",
    ] {
        let answer = server.get(url).await;
        assert_eq!(answer.status, 401, "{url}");
        assert_eq!(
            answer.header("www-authenticate"),
            "Basic realm=\"Phonebook\""
        );
    }
    assert_eq!(server.get("/phonebook.xml").await.status, 200);
    // admin:wrong, admin, admin:se:cr:et
    for (encoded, status) in [
        ("YWRtaW46d3Jvbmc=", 401),
        ("YWRtaW4=", 401),
        ("YWRtaW46c2U6Y3I6ZXQ=", 200),
    ] {
        let header = format!("Basic {encoded}");
        let answer = server
            .get_with("/api/entries", &[("Authorization", &header)])
            .await;
        assert_eq!(answer.status, status, "{encoded}");
    }
}

#[tokio::test]
async fn serves_the_web_interface() {
    let server = Server::new();
    for (url, kind) in [
        ("/", "text/html; charset=utf-8"),
        ("/settings.html", "text/html; charset=utf-8"),
        ("/about.html", "text/html; charset=utf-8"),
        ("/css/main.css", "text/css; charset=utf-8"),
        ("/app.js", "text/javascript; charset=utf-8"),
    ] {
        let answer = server.get(url).await;
        assert_eq!(
            (answer.status.as_u16(), answer.header("content-type")),
            (200, kind),
            "{url}"
        );
        assert!(!answer.body.contains("{{version}}"));
        let tag = [("If-None-Match", answer.header("etag"))];
        assert_eq!(server.get_with(url, &tag).await.status, 304);
    }
    let about = server.get("/about.html").await.body;
    assert!(about.contains(concat!("Version ", env!("CARGO_PKG_VERSION"))));
}

// --- import and export ---

#[tokio::test]
async fn imports_vcards() {
    let server = Server::new();
    server.write(
        "settings.json",
        json!({"phoneFormatConversion": true, "localCountryCode": "+49"}),
    );
    let card = b"BEGIN:VCARD\r\nN:Doe;Jane\r\nTEL;TYPE=CELL:+49176\r\nEND:VCARD\r\n";
    let answer = server.upload("/api/import", "file", card).await;
    assert_eq!(answer.json(), json!({"imported": 1}));
    assert_eq!(server.entries()[0]["mobile1"], "0176");
    assert_eq!(
        server
            .upload("/api/import", "file", b"nothing")
            .await
            .status,
        400
    );
    let answer = server.upload("/api/import", "other", card).await;
    assert_eq!(
        answer.json()["error"],
        "Upload rejected: Unexpected file field"
    );
}

#[tokio::test]
async fn an_export_can_be_imported_again() {
    let server = Server::new();
    server.write(
        "phonebook.json",
        json!({"entries": [{"id": "1", "surname": "A", "home1": "1"}]}),
    );
    let export = server.get("/api/export").await;
    assert_eq!(
        export.header("content-disposition"),
        "attachment; filename=\"phonebook.json\""
    );
    let file = format!("\u{feff}{}", export.body);
    let answer = server
        .upload("/api/import-json?mode=replace", "file", file.as_bytes())
        .await;
    assert_eq!(answer.json(), json!({"imported": 1, "replaced": true}));
    assert_eq!(server.surnames(), ["A"]);
    server
        .upload("/api/import-json", "file", file.as_bytes())
        .await;
    assert_eq!(server.surnames(), ["A", "A"]);
}

#[tokio::test]
async fn a_broken_import_changes_nothing() {
    let server = Server::new();
    let before = json!({"entries": [contact(json!({"id": "1", "surname": "Old"}))]});
    server.write("phonebook.json", &before);
    for bad in [
        "{",
        "null",
        "{}",
        r#"{"entries": [{"surname": "A"}, null]}"#,
    ] {
        let answer = server
            .upload("/api/import-json?mode=replace", "file", bad.as_bytes())
            .await;
        assert_eq!(answer.status, 400, "{bad}");
    }
    let half = json!({
        "newEntries": [{"surname": "New"}],
        "duplicates": [{"imported": null, "existing": null, "strategy": "replace"}],
        "perDuplicate": true,
    });
    assert_eq!(
        server
            .send("POST", "/api/import-confirm", half)
            .await
            .status,
        400
    );
    assert_eq!(server.read("phonebook.json"), before.to_string());
}

#[tokio::test]
async fn the_preview_finds_duplicates() {
    let server = Server::new();
    let entries = [
        contact(json!({"id": "1", "surname": "Old", "home1": "5"})),
        contact(json!({"id": "2", "surname": "Doe"})),
    ];
    server.write("phonebook.json", json!({ "entries": entries }));
    let import = json!({"entries": [
        {"surname": "P", "home1": "5"}, {"surname": "Q", "mobile1": "5"}, {"surname": "DOE"}, {"surname": "New"},
    ]});
    let preview = server
        .upload("/api/import-preview", "file", import.to_string().as_bytes())
        .await
        .json();
    let duplicates = preview["duplicates"].as_array().unwrap();
    let found: Vec<_> = duplicates
        .iter()
        .map(|found| {
            json!([
                found["imported"]["surname"],
                found["existing"]["id"],
                found["matchType"]
            ])
        })
        .collect();
    assert_eq!(
        json!(found),
        json!([
            ["P", "1", "phone"],
            ["Q", "1", "phone"],
            ["DOE", "2", "name"]
        ])
    );
    assert_eq!(
        preview["newEntries"],
        json!([contact(json!({"surname": "New"}))])
    );
    assert_eq!(preview["totalParsed"], 4);
}

#[tokio::test]
async fn each_duplicate_has_its_own_strategy() {
    let server = Server::new();
    let entries: Vec<_> = ["merge", "replace", "ignore"]
        .iter()
        .map(|id| contact(json!({"id": id, "surname": "Old", "home1": "1"})))
        .collect();
    server.write("phonebook.json", json!({ "entries": entries }));
    let imported = json!({"surname": "New", "home1": "9", "mobile1": "2"});
    let duplicates: Vec<_> = ["merge", "replace", "ignore", "gone"]
        .iter()
        // The browser can have an old state of the contact
        .map(
            |id| json!({"imported": imported, "existing": {"id": id, "home1": ""}, "strategy": id}),
        )
        .collect();
    let body = json!({"newEntries": [{"surname": "Added"}], "duplicates": duplicates, "perDuplicate": true});
    let answer = server.send("POST", "/api/import-confirm", body).await;
    assert_eq!(answer.json(), json!({"imported": 3}));
    let entries = server.entries();
    let state =
        |index: usize| ["surname", "home1", "mobile1"].map(|name| entries[index][name].clone());
    assert_eq!(json!(state(0)), json!(["Old", "1", "2"]));
    assert_eq!(json!(state(1)), json!(["New", "9", "2"]));
    assert_eq!(json!(state(2)), json!(["Old", "1", ""]));
    assert_eq!(json!(state(3)), json!(["Added", "", ""]));
}

#[tokio::test]
async fn imports_2000_contacts() {
    let server = Server::new();
    let new: Vec<_> = (0..2000)
        .map(|number| contact(json!({"surname": number.to_string()})))
        .collect();
    let answer = server
        .send("POST", "/api/import-confirm", json!({ "newEntries": new }))
        .await;
    assert_eq!(answer.json(), json!({"imported": 2000}));
}

#[tokio::test]
async fn finds_duplicates_in_the_phonebook() {
    let server = Server::new();
    let entries = [
        contact(json!({"id": "1", "surname": "A", "home1": "5", "mobile1": "5"})),
        contact(json!({"id": "2", "surname": "a", "home1": "5"})),
        contact(json!({"id": "3", "surname": "B", "home1": "7", "mobile1": "7"})),
        contact(json!({"id": "4", "surname": "C", "office1": " 5 "})),
    ];
    server.write("phonebook.json", json!({ "entries": entries }));
    let found = server.get("/api/entries/find-duplicates").await.json();
    let groups: Vec<_> = found["duplicates"]
        .as_array()
        .unwrap()
        .iter()
        .map(|group| {
            json!([
                group["type"],
                group["key"],
                group["entries"].as_array().unwrap().len()
            ])
        })
        .collect();
    assert_eq!(json!(groups), json!([["name", "a|", 2], ["phone", "5", 3]]));
}

// --- settings and data files ---

#[tokio::test]
async fn converts_all_contacts() {
    let server = Server::new();
    let entries = [
        contact(json!({"id": "1", "home1": "+49301"})),
        contact(json!({"id": "2", "home1": "0302"})),
    ];
    server.write("phonebook.json", json!({ "entries": entries }));
    server.write("settings.json", json!({"phoneFormatConversion": true}));
    let status = server.get("/api/entries/conversion-status").await.json();
    assert_eq!(
        status,
        json!({"unconvertedCount": 0, "totalCount": 2, "isConfigured": false})
    );
    server
        .send("PUT", "/api/settings", json!({"localCountryCode": "+49"}))
        .await;
    let status = server.get("/api/entries/conversion-status").await.json();
    assert_eq!(
        status,
        json!({"unconvertedCount": 1, "totalCount": 2, "isConfigured": true})
    );
    let answer = server
        .send("POST", "/api/entries/convert-all", "")
        .await
        .json();
    assert_eq!(answer, json!({"convertedCount": 1, "totalCount": 2}));
    assert_eq!(server.entries()[0]["home1"], "0301");
}

#[tokio::test]
async fn invalid_settings_are_refused() {
    let server = Server::new();
    for bad in [
        json!({"localCountryCode": 49}),
        json!({"localCountryCode": "Germany"}),
        json!({"removeSpaces": "yes"}),
        json!({"gigaset": null}),
        json!({"gigaset": {"deviceUrl": 5}}),
        json!([]),
    ] {
        assert_eq!(
            server.send("PUT", "/api/settings", &bad).await.status,
            400,
            "{bad}"
        );
    }
    assert!(!server.exists("settings.json"));
}

#[tokio::test]
async fn the_password_is_encrypted_and_never_sent() {
    let server = Server::new();
    let update =
        json!({"gigaset": {"deviceUrl": "box", "username": "admin", "password": "geheim"}});
    let answer = server.send("PUT", "/api/settings", update).await;
    assert_eq!(answer.json()["gigaset"]["hasPassword"], true);
    assert!(!answer.body.contains("password\""));
    assert!(!server.read("settings.json").contains("geheim"));
    // Other settings don't touch it
    let stored =
        |server: &Server| -> Value { serde_json::from_str(&server.read("settings.json")).unwrap() };
    let before = stored(&server)["gigaset"]["password"].clone();
    server
        .send(
            "PUT",
            "/api/settings",
            json!({"gigaset": {"showRefreshReminder": false}}),
        )
        .await;
    assert_eq!(stored(&server)["gigaset"]["password"], before);
}

#[tokio::test]
async fn damaged_files_are_never_overwritten() {
    let server = Server::new();
    for damaged in ["{\"entries\":[{\"id\"", "{}", "null", ""] {
        server.write("phonebook.json", damaged);
        let answer = server
            .send("POST", "/api/entries", json!({"surname": "A"}))
            .await;
        assert_eq!(answer.status, 500);
        assert!(
            answer.json()["error"]
                .as_str()
                .unwrap()
                .contains("phonebook.json")
        );
        assert_eq!(server.get("/phonebook.xml").await.status, 500);
        assert_eq!(server.read("phonebook.json"), damaged);
    }
    server.write("settings.json", "{");
    let answer = server
        .send("PUT", "/api/settings", json!({"removeSpaces": true}))
        .await;
    assert_eq!(answer.status, 500);
    assert_eq!(server.read("settings.json"), "{");
}

#[tokio::test]
async fn contacts_can_be_edited_while_other_files_are_damaged() {
    let server = Server::new();
    server.write("settings.json", "{");
    server.write("timestamps.json", "null");
    let answer = server
        .send("POST", "/api/entries", json!({"surname": "A"}))
        .await;
    assert_eq!(answer.status, 201);
}

// --- Gigaset device ---

/// Reads a whole request and returns its first line.
fn read_request(stream: &TcpStream) -> String {
    let mut lines = BufReader::new(stream);
    let mut first = String::new();
    lines.read_line(&mut first).unwrap();
    let mut length = 0;
    loop {
        let mut line = String::new();
        lines.read_line(&mut line).unwrap();
        let line = line.trim().to_lowercase();
        if line.is_empty() {
            break;
        }
        if let Some(value) = line.strip_prefix("content-length:") {
            length = value.trim().parse().unwrap();
        }
    }
    // Closing the connection with unread data would reset it
    lines.read_exact(&mut vec![0; length]).unwrap();
    first.trim().to_owned()
}

/// A Gigaset device with one answer per connection. The thread returns the
/// first line of all requests.
fn device(answers: Vec<(&'static str, &'static str)>) -> (String, JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/ignored/path", listener.local_addr().unwrap());
    let answer = move |(status, body): (&str, &str)| {
        let (mut stream, _) = listener.accept().unwrap();
        let request = read_request(&stream);
        let length = body.len();
        write!(
            stream,
            "HTTP/1.1 {status}\r\nContent-Length: {length}\r\nConnection: close\r\n\r\n{body}"
        )
        .unwrap();
        request
    };
    let thread = std::thread::spawn(move || answers.into_iter().map(answer).collect());
    (url, thread)
}

async fn configure(server: &Server, url: &str) {
    let gigaset = json!({"deviceUrl": url, "username": "admin", "password": "x"});
    server
        .send("PUT", "/api/settings", json!({ "gigaset": gigaset }))
        .await;
}

#[tokio::test]
async fn a_refresh_logs_in_and_out() {
    let server = Server::new();
    let answer = server.send("POST", "/api/gigaset/refresh", "").await;
    assert_eq!(answer.status, 400);

    let (url, device) = device(vec![
        ("200 OK", r#"{"token": "t"}"#),
        ("200 OK", ""),
        ("200 OK", ""),
    ]);
    configure(&server, &url).await;
    server
        .send("POST", "/api/entries", json!({"surname": "A"}))
        .await;
    assert_eq!(
        server.get("/api/gigaset/status").await.json()["needsRefresh"],
        true
    );
    tokio::time::sleep(Duration::from_millis(5)).await;
    let answer = server.send("POST", "/api/gigaset/refresh", "").await.json();
    assert_eq!(
        answer,
        json!({"success": true, "message": "Phonebook refresh triggered successfully"})
    );
    assert_eq!(
        server.get("/api/gigaset/status").await.json()["needsRefresh"],
        false
    );
    let requests = device.join().unwrap();
    assert_eq!(
        requests,
        [
            "POST /api/auth/login HTTP/1.1",
            "POST /api/system/central-phonebook?action=refreshPhonebook HTTP/1.1",
            "POST /api/auth/logout HTTP/1.1",
        ]
    );
}

#[tokio::test]
async fn device_errors_are_explained() {
    let server = Server::new();
    let login = r#"{"token": "t"}"#;
    for (answers, message) in [
        (
            vec![("401 Unauthorized", "")],
            "Invalid username or password",
        ),
        (
            vec![("409 Conflict", "")],
            "Another admin session is active on the device",
        ),
        (
            vec![("500 Error", r#"{"message": "busy"}"#)],
            "Login failed: busy",
        ),
        (
            vec![("200 OK", "<html>")],
            "Login succeeded but no token received",
        ),
        (
            vec![("200 OK", login), ("503 Error", ""), ("200 OK", "")],
            "Refresh failed: HTTP 503",
        ),
    ] {
        let (url, device) = device(answers);
        configure(&server, &url).await;
        let answer = server.send("POST", "/api/gigaset/refresh", "").await.json();
        assert_eq!(answer, json!({"success": false, "message": message}));
        device.join().unwrap();
    }
    for (url, message) in [
        (
            "http://127.0.0.1:1",
            "Connection refused - check device URL",
        ),
        (
            "http://no-such-host.invalid",
            "Device not found - check hostname",
        ),
        ("https://", "Invalid device URL"),
    ] {
        let test = json!({"deviceUrl": url, "username": "a", "password": "b"});
        let answer = server.send("POST", "/api/gigaset/test", test).await.json();
        assert_eq!(answer["message"], message);
    }
}

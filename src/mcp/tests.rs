//! The server end to end: an MCP client talks to `Tools` over a pipe, on the engine's
//! in-memory mail server (`nimbra_core::testing::Fake`). Nothing opens the keychain or the
//! network. One test, as the accounts and levels are the process's.

use std::sync::Arc;

use nimbra_core::mail;
use nimbra_core::testing::Fake;
use rmcp::ServiceExt;
use rmcp::model::{CallToolRequestParams, CallToolResult};
use serde_json::{Value, json};

use super::TEST_ACCOUNTS;
use super::access::{self, Access, Level};
use super::tools::Tools;

/// `levels`, with each of `names` allowed, as the user allowed them when they connected.
fn allowing(mut levels: Access, names: &[&str]) -> Access {
    for name in names {
        levels.clients.push(access::Client {
            name: name.to_string(),
            allowed: true,
            answered_ms: 1,
            seen_ms: 0,
        });
    }
    levels
}

async fn call(
    client: &rmcp::service::RunningService<rmcp::RoleClient, ()>,
    tool: &str,
    arguments: Value,
) -> CallToolResult {
    let arguments = arguments.as_object().cloned().unwrap_or_default();
    client
        .call_tool(CallToolRequestParams::new(tool.to_string()).with_arguments(arguments))
        .await
        .expect("tools/call")
}

fn structured(result: &CallToolResult) -> Value {
    assert_ne!(result.is_error, Some(true), "{:?}", result.content);
    result
        .structured_content
        .clone()
        .expect("structured content")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn assistants_reach_only_what_each_account_allows() {
    let _serial = super::tests_serial().await;
    let work = Fake::new("work@example.com");
    work.add(Fake::thread("t1", &["INBOX"], 1_000));
    work.add(Fake::thread("t2", &["INBOX"], 2_000));
    work.labels
        .lock()
        .unwrap()
        .push(mail::Label::new("Label_1", "Receipts"));
    let home = Fake::new("home@example.com");
    home.add(Fake::thread("h1", &["INBOX"], 3_000));
    *TEST_ACCOUNTS.lock().unwrap() = vec![
        (
            "".into(),
            "work@example.com".into(),
            work.clone() as Arc<mail::Client>,
        ),
        (
            "a1".into(),
            "home@example.com".into(),
            home.clone() as Arc<mail::Client>,
        ),
    ];
    let mut levels = Access::default();
    levels.levels.insert("".into(), Level::Read);
    access::set_loaded(allowing(levels, &["Test"]));

    let (server_end, client_end) = tokio::io::duplex(64 * 1024);
    tokio::spawn(async move {
        let server = Tools::new("Test").serve(server_end).await.expect("server");
        let _ = server.waiting().await;
    });
    let client = ().serve(client_end).await.expect("client");

    // Read only: no draft or send tools offered.
    let tools: Vec<String> = client
        .list_all_tools()
        .await
        .expect("tools/list")
        .into_iter()
        .map(|t| t.name.to_string())
        .collect();
    for name in [
        "list_accounts",
        "list_mailboxes",
        "list_threads",
        "search_threads",
        "read_thread",
        "list_attachments",
    ] {
        assert!(
            tools.contains(&name.to_string()),
            "{name} missing from {tools:?}"
        );
    }
    assert!(!tools.iter().any(|t| t.contains("draft")));

    // Only the account that allows something is named.
    let accounts = structured(&call(&client, "list_accounts", json!({})).await);
    assert_eq!(
        accounts,
        json!({"accounts": [{"email": "work@example.com", "kind": "imap", "allows": "read"}]})
    );

    // An account that allows nothing is as if it weren't there.
    let refused = call(
        &client,
        "list_threads",
        json!({"account": "home@example.com"}),
    )
    .await;
    assert_eq!(refused.is_error, Some(true));

    // A page of the inbox, newest first, with a cursor.
    let page = structured(
        &call(
            &client,
            "list_threads",
            json!({"account": "WORK@example.com", "limit": 1}),
        )
        .await,
    );
    assert_eq!(page["threads"][0]["thread_id"], "t2");
    assert_eq!(page["threads"][0]["account"], "work@example.com");
    assert_eq!(page["next_cursor"], "1");

    // Labels by id.
    let mailboxes = structured(
        &call(
            &client,
            "list_mailboxes",
            json!({"account": "work@example.com"}),
        )
        .await,
    );
    assert!(
        mailboxes["mailboxes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["id"] == "Label_1" && m["name"] == "Receipts")
    );

    // Search across every readable account: the home account's thread isn't searched.
    let found = structured(&call(&client, "search_threads", json!({"query": "Subject"})).await);
    let ids: Vec<&str> = found["threads"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["thread_id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["t2", "t1"]);

    // A thread, marked as the sender's.
    let thread = structured(
        &call(
            &client,
            "read_thread",
            json!({"account": "work@example.com", "thread_id": "t1"}),
        )
        .await,
    );
    let body = thread["messages"][0]["body"].as_str().unwrap();
    assert!(
        body.starts_with("<untrusted_email_body from=\"t1@example.com\">"),
        "{body}"
    );
    assert!(body.ends_with("</untrusted_email_body>"));

    // Every call is in the log, the refused one as refused.
    let log = access::TEST_LOG.lock().unwrap().clone();
    assert!(log.iter().any(|e| e.tool == "list_threads"
        && e.account == "home@example.com"
        && e.outcome == access::Outcome::Refused));
    // The log is the process's: other tests' calls may be in it too. This one's
    // accounts' entries are all from its assistant.
    assert!(
        log.iter()
            .filter(|e| e.account == "work@example.com" || e.account == "home@example.com")
            .all(|e| e.client == "Test")
    );
    let _ = client.cancel().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_assistant_forgotten_while_connected_gets_nothing_more() {
    let _serial = super::tests_serial().await;
    let mail = Fake::new("me@example.com");
    mail.add(Fake::thread("t1", &["INBOX"], 1_000));
    *TEST_ACCOUNTS.lock().unwrap() = vec![(
        "".into(),
        "me@example.com".into(),
        mail.clone() as Arc<mail::Client>,
    )];
    let mut levels = Access::default();
    levels.levels.insert("".into(), Level::Read);
    access::set_loaded(allowing(levels, &["Test"]));
    let (server_end, client_end) = tokio::io::duplex(64 * 1024);
    tokio::spawn(async move {
        let server = Tools::new("Test").serve(server_end).await.expect("server");
        let _ = server.waiting().await;
    });
    let client = ().serve(client_end).await.expect("client");
    let accounts = call(&client, "list_accounts", json!({})).await;
    assert_eq!(
        structured(&accounts)["accounts"][0]["email"],
        "me@example.com"
    );

    // Settings › Assistants MCP › Forget, while it stays connected.
    let test = access::loaded()
        .and_then(|a| a.clients.into_iter().find(|c| c.name == "Test"))
        .expect("allowed");
    access::change(|a| a.forget_client(&test)).unwrap();
    let tools = client.list_all_tools().await.expect("tools/list");
    let names: Vec<_> = tools.iter().map(|t| t.name.to_string()).collect();
    assert!(names.is_empty(), "no tools offered: {names:?}");
    let arguments = json!({"account": "me@example.com"})
        .as_object()
        .cloned()
        .unwrap();
    let read = client
        .call_tool(CallToolRequestParams::new("list_threads").with_arguments(arguments))
        .await;
    assert!(
        read.is_err() || read.as_ref().is_ok_and(|r| r.is_error == Some(true)),
        "refused: {read:?}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn drafts_and_triage_follow_the_level_and_their_writer() {
    // Its own accounts and levels: tests run one after another here (`serial`).
    let _serial = super::tests_serial().await;
    let mail = Fake::new("me@example.com");
    mail.add(Fake::thread("t1", &["INBOX"], 1_000));
    *TEST_ACCOUNTS.lock().unwrap() = vec![(
        "".into(),
        "me@example.com".into(),
        mail.clone() as Arc<mail::Client>,
    )];
    let mut levels = Access::default();
    levels.levels.insert("".into(), Level::Drafts);
    access::set_loaded(allowing(levels, &["Writer", "Other"]));

    let connect = |name: &'static str| async move {
        let (server_end, client_end) = tokio::io::duplex(64 * 1024);
        tokio::spawn(async move {
            let server = Tools::new(name).serve(server_end).await.expect("server");
            let _ = server.waiting().await;
        });
        ().serve(client_end).await.expect("client")
    };
    let writer = connect("Writer").await;
    let other = connect("Other").await;

    let tools: Vec<String> = writer
        .list_all_tools()
        .await
        .unwrap()
        .into_iter()
        .map(|t| t.name.to_string())
        .collect();
    assert!(tools.contains(&"create_draft".to_string()));
    assert!(tools.contains(&"change_threads".to_string()));
    assert!(!tools.contains(&"send_draft".to_string()), "{tools:?}");

    // A typo never becomes a recipient.
    let typo = call(
        &writer,
        "create_draft",
        json!({"account": "me@example.com", "to": ["ana at example"], "body": "Hi"}),
    )
    .await;
    assert_eq!(typo.is_error, Some(true));

    let made = structured(
        &call(
            &writer,
            "create_draft",
            json!({"account": "me@example.com", "to": ["ana@example.com"], "subject": "Lunch", "body": "Tomorrow?"}),
        )
        .await,
    );
    let id = made["draft_id"].as_str().unwrap().to_string();
    assert_eq!(made["to"], "ana@example.com");
    assert_eq!(made["subject"], "Lunch");
    assert_eq!(mail.drafts.lock().unwrap().len(), 1);

    // Another assistant can't touch it.
    let taken = call(
        &other,
        "delete_draft",
        json!({"account": "me@example.com", "draft_id": id}),
    )
    .await;
    assert_eq!(taken.is_error, Some(true));
    assert_eq!(mail.drafts.lock().unwrap().len(), 1);

    let changed = structured(
        &call(
            &writer,
            "update_draft",
            json!({"account": "me@example.com", "draft_id": id, "subject": "Lunch Friday"}),
        )
        .await,
    );
    assert_eq!(changed["subject"], "Lunch Friday");
    assert_eq!(changed["to"], "ana@example.com");
    let id = changed["draft_id"].as_str().unwrap().to_string();

    // Sending isn't offered below the send level, and isn't there to call.
    let arguments = json!({"account": "me@example.com", "draft_id": id});
    let send = writer
        .call_tool(
            CallToolRequestParams::new("send_draft")
                .with_arguments(arguments.as_object().cloned().unwrap()),
        )
        .await;
    assert!(send.is_err(), "send_draft must not be callable: {send:?}");
    assert!(mail.sent.lock().unwrap().is_empty());

    // Triage: archived.
    let archived = structured(
        &call(
            &writer,
            "change_threads",
            json!({"account": "me@example.com", "thread_ids": ["t1"], "change": "archive"}),
        )
        .await,
    );
    assert_eq!(archived["changed"], json!(["t1"]));
    assert!(!mail.labels_of("t1").contains(&"INBOX".to_string()));

    // Files: one it writes goes on the draft; one from mail must be in the thread; never
    // a path, and never a kind that runs.
    let with_file = structured(
        &call(
            &writer,
            "update_draft",
            json!({"account": "me@example.com", "draft_id": id,
                "add_attachments": [{"name": "totals.csv", "text": "a,b\n1,2\n"}]}),
        )
        .await,
    );
    assert_eq!(with_file["attachments"], json!(["totals.csv"]));
    let id = with_file["draft_id"].as_str().unwrap().to_string();
    let saved = mail.drafts.lock().unwrap()[&id].files.clone();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].mime, "text/csv");
    assert_eq!(saved[0].bytes, b"a,b\n1,2\n");
    for refused in [
        json!([{"name": "run.sh", "text": "rm -rf ~"}]),
        json!([{"name": "/home/me/.ssh/id_rsa.txt", "text": "x"}]),
        json!([{"thread_id": "t1", "message_id": "t1-1", "attachment_id": "nope"}]),
        json!([{"thread_id": "t1", "name": "a.txt", "text": "both"}]),
    ] {
        let result = call(
            &writer,
            "update_draft",
            json!({"account": "me@example.com", "draft_id": id, "add_attachments": refused}),
        )
        .await;
        assert_eq!(result.is_error, Some(true), "{refused}");
    }
    // A file on this computer: refused, saying where the user allows it, until they do;
    // then from the folder they chose only.
    let dir = crate::folders::sandbox().join("mcp-files");
    std::fs::create_dir_all(dir.join("allowed")).unwrap();
    std::fs::write(dir.join("allowed/plan.pdf"), b"%PDF-1.7").unwrap();
    std::fs::write(dir.join("other.pdf"), b"%PDF-1.7").unwrap();
    let path = |name: &str| dir.join(name).display().to_string();
    let off = call(
        &writer,
        "update_draft",
        json!({"account": "me@example.com", "draft_id": id,
            "add_attachments": [{"path": path("allowed/plan.pdf")}]}),
    )
    .await;
    assert_eq!(off.is_error, Some(true));
    assert!(
        format!("{:?}", off.content).contains("Files on this "),
        "{off:?}"
    );
    access::change(|a| a.files = super::local::Files::Folder(dir.join("allowed"))).unwrap();
    let outside = call(
        &writer,
        "update_draft",
        json!({"account": "me@example.com", "draft_id": id,
            "add_attachments": [{"path": path("other.pdf")}]}),
    )
    .await;
    assert_eq!(outside.is_error, Some(true));
    assert!(format!("{:?}", outside.content).contains("outside the folder"));
    let with_pdf = structured(
        &call(
            &writer,
            "update_draft",
            json!({"account": "me@example.com", "draft_id": id,
                "add_attachments": [{"path": path("allowed/plan.pdf")}]}),
        )
        .await,
    );
    // (The fake server reads a draft back without the files uploaded to it, so the
    // earlier totals.csv isn't carried over here as a real server's draft carries it.)
    assert_eq!(with_pdf["attachments"], json!(["plan.pdf"]));
    let id = with_pdf["draft_id"].as_str().unwrap().to_string();
    let saved = mail.drafts.lock().unwrap()[&id].files.clone();
    assert_eq!(saved.len(), 1);
    assert_eq!(saved[0].mime, "application/pdf");
    assert_eq!(saved[0].bytes, b"%PDF-1.7");
    // The log names the file, for the user to see what was taken.
    let logged = access::TEST_LOG.lock().unwrap().clone();
    assert!(
        logged
            .iter()
            .any(|e| e.tool == "update_draft" && e.detail.contains("plan.pdf")),
        "{logged:?}"
    );
    access::change(|a| a.files = super::local::Files::Off).unwrap();
    let missing = call(
        &writer,
        "update_draft",
        json!({"account": "me@example.com", "draft_id": id, "remove_attachments": ["nope.pdf"]}),
    )
    .await;
    assert_eq!(missing.is_error, Some(true));
    let made_with = structured(
        &call(
            &writer,
            "create_draft",
            json!({"account": "me@example.com", "to": ["ana@example.com"], "body": "Here",
                "attachments": [{"name": "notes.md", "text": "# Notes"}]}),
        )
        .await,
    );
    assert_eq!(made_with["attachments"], json!(["notes.md"]));
    let other_id = made_with["draft_id"].as_str().unwrap().to_string();
    let gone = call(
        &writer,
        "delete_draft",
        json!({"account": "me@example.com", "draft_id": other_id}),
    )
    .await;
    assert_ne!(gone.is_error, Some(true));

    let deleted = call(
        &writer,
        "delete_draft",
        json!({"account": "me@example.com", "draft_id": id}),
    )
    .await;
    assert_ne!(deleted.is_error, Some(true));
    assert!(mail.drafts.lock().unwrap().is_empty());
    let _ = writer.cancel().await;
    let _ = other.cancel().await;
}

/// The helper as built beside the tests (`target/<profile>/nimbra-mcp`). `cargo test`
/// builds only the tests, so a checkout that never built the helper (CI) builds it
/// here, once, with the cargo running the tests and in their profile.
#[cfg(target_os = "macos")]
fn helper() -> std::path::PathBuf {
    static BUILT: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();
    BUILT
        .get_or_init(|| {
            // The first folder above this test that holds it (where cargo puts the
            // tests moves).
            let find = || {
                let exe = std::env::current_exe().unwrap();
                exe.ancestors()
                    .map(|dir| dir.join("nimbra-mcp"))
                    .find(|helper| helper.is_file())
            };
            if let Some(helper) = find() {
                return helper;
            }
            // Into the tests' own target folder (the one above `<profile>/`), not the
            // default one: `cargo llvm-cov` runs them from `target/llvm-cov-target`.
            let profile = if cfg!(debug_assertions) {
                "debug"
            } else {
                "release"
            };
            let exe = std::env::current_exe().unwrap();
            let target = exe
                .ancestors()
                .find(|dir| dir.file_name().is_some_and(|name| name == profile))
                .and_then(|dir| dir.parent())
                .expect("the tests' target folder");
            let mut build = std::process::Command::new(env!("CARGO"));
            build
                .args(["build", "--bin", "nimbra-mcp", "--target-dir"])
                .arg(target)
                .current_dir(env!("CARGO_MANIFEST_DIR"));
            if !cfg!(debug_assertions) {
                build.arg("--release");
            }
            let built = build.status().expect("cargo, to build the helper");
            assert!(built.success(), "couldn't build the helper");
            find().expect("the helper, just built")
        })
        .clone()
}

/// Talks MCP through the real helper, over a socket, to the real listener: the greeting,
/// the version, the assistant allowed by name, and a tools/list at the end.
#[cfg(target_os = "macos")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_assistant_reaches_the_tools_through_the_helper() {
    use std::io::{BufRead, BufReader, Write};

    let _serial = super::tests_serial().await;
    *TEST_ACCOUNTS.lock().unwrap() = Vec::new();
    let path = std::env::temp_dir().join(format!("nmcp-{}.sock", std::process::id()));
    let listener = super::peer::Listener::bind_at(path.clone()).expect("listening");
    // The helper's parent is this test: allowed by that name.
    let me = super::peer::name_of(std::process::id() as i32).expect("this process's name");
    let mut levels = Access::default();
    levels.clients.push(access::Client {
        name: me.clone(),
        allowed: true,
        answered_ms: 1,
        seen_ms: 0,
    });
    access::set_loaded(levels);
    access::TEST_ON.store(true, std::sync::atomic::Ordering::SeqCst);
    let (_stop, stopped) = tokio::sync::watch::channel(false);
    let accepting = tokio::spawn(async move {
        let connection = listener.accept().await.expect("a connection");
        assert_eq!(connection.client, me);
        assert!(connection.trusted);
        super::connected(connection, stopped).await;
        listener.close();
    });

    let helper = helper();
    let socket = path.clone();
    let lines = tokio::task::spawn_blocking(move || {
        let mut child = std::process::Command::new(helper)
            .env("NIMBRA_MCP_SOCKET", &socket)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .expect("the helper");
        let mut stdin = child.stdin.take().unwrap();
        let mut stdout = BufReader::new(child.stdout.take().unwrap());
        let mut said = Vec::new();
        let mut ask = |message: &str, reply: bool| {
            writeln!(stdin, "{message}").unwrap();
            stdin.flush().unwrap();
            if reply {
                let mut line = String::new();
                stdout.read_line(&mut line).unwrap();
                said.push(line);
            }
        };
        ask(
            r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"test","version":"1"}}}"#,
            true,
        );
        ask(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#, false);
        ask(r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#, true);
        drop(stdin);
        let _ = child.wait();
        said
    })
    .await
    .unwrap();
    let hello: Value = serde_json::from_str(&lines[0]).expect("an answer to initialize");
    assert_eq!(hello["result"]["serverInfo"]["name"], "nimbra", "{hello}");
    let tools: Value = serde_json::from_str(&lines[1]).expect("an answer to tools/list");
    // No account allows anything: only the read tools' level is offered (none above it).
    let names: Vec<&str> = tools["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert!(!names.contains(&"send_draft"), "{names:?}");
    let _ = tokio::time::timeout(std::time::Duration::from_secs(5), accepting).await;
    access::TEST_ON.store(false, std::sync::atomic::Ordering::SeqCst);
    let _ = std::fs::remove_file(&path);
}

/// A helper of another version is told so, and gets nothing more.
#[cfg(target_os = "macos")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_helper_of_another_version_is_refused() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let _serial = super::tests_serial().await;
    let path = std::env::temp_dir().join(format!("nmcp-v-{}.sock", std::process::id()));
    let listener = super::peer::Listener::bind_at(path.clone()).expect("listening");
    let (_stop, stopped) = tokio::sync::watch::channel(false);
    tokio::spawn(async move {
        let connection = listener.accept().await.expect("a connection");
        super::connected(connection, stopped).await;
    });
    let mut stream = tokio::net::UnixStream::connect(&path).await.unwrap();
    let mut hello = super::place::GREETING.to_vec();
    hello.push(super::place::VERSION + 1);
    stream.write_all(&hello).await.unwrap();
    let mut answer = Vec::new();
    stream.read_to_end(&mut answer).await.unwrap();
    assert_eq!(answer, [super::place::UNKNOWN_VERSION]);
    let _ = std::fs::remove_file(&path);
}

/// The socket is the user's only.
#[cfg(unix)]
#[tokio::test]
async fn the_socket_is_the_users_only() {
    use std::os::unix::fs::PermissionsExt;
    // In a folder of its own: the listener refuses one that isn't the user's only, as
    // Linux's shared /tmp is.
    let dir = std::env::temp_dir().join(format!("nmcp-m-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    let path = dir.join("mcp.sock");
    let listener = super::peer::Listener::bind_at(path.clone()).expect("listening");
    let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
    // A second one isn't let in while the first listens.
    assert!(super::peer::Listener::bind_at(path.clone()).is_err());
    listener.close();
    assert!(!path.exists());
    let _ = std::fs::remove_dir(&dir);
}

/// Listening leaves the process's umask alone: a folder another thread makes meanwhile can
/// still be opened (a build started then made folders without the x bit, and failed).
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn listening_leaves_other_threads_folders_openable() {
    use std::os::unix::fs::PermissionsExt;
    use std::sync::atomic::{AtomicBool, Ordering};
    let dir = std::env::temp_dir().join(format!("nmcp-u-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    let done = Arc::new(AtomicBool::new(false));
    let maker = {
        let (made, done) = (dir.join("made"), done.clone());
        std::thread::spawn(move || {
            let mut shut = 0;
            while !done.load(Ordering::Relaxed) {
                std::fs::create_dir(&made).unwrap();
                let mode = std::fs::metadata(&made).unwrap().permissions().mode();
                if mode & 0o100 == 0 {
                    shut += 1;
                }
                std::fs::remove_dir(&made).unwrap();
            }
            shut
        })
    };
    let path = dir.join("mcp.sock");
    for _ in 0..500 {
        super::peer::Listener::bind_at(path.clone())
            .expect("listening")
            .close();
    }
    done.store(true, Ordering::Relaxed);
    assert_eq!(maker.join().unwrap(), 0, "folders made without the x bit");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The helper's signature decides: one signed by Nimbra's team as the helper passes, the
/// unsigned development build doesn't. Needs a signed copy (it calls codesign's output, not
/// codesign): NIMBRA_SIGNED_HELPER=<path> cargo test signature -- --ignored
#[cfg(target_os = "macos")]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore]
async fn only_nimbras_signed_helper_passes_the_signature_check() {
    let signed = std::path::PathBuf::from(
        std::env::var_os("NIMBRA_SIGNED_HELPER").expect("NIMBRA_SIGNED_HELPER"),
    );
    for (helper, expected) in [(signed, true), (helper(), false)] {
        let path = std::env::temp_dir().join(format!("nmcp-s-{}.sock", std::process::id()));
        let listener = super::peer::Listener::bind_at(path.clone()).expect("listening");
        let mut child = std::process::Command::new(&helper)
            .env("NIMBRA_MCP_SOCKET", &path)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .expect("the helper");
        let connection = listener.accept().await.expect("a connection");
        assert_eq!(
            super::peer::signed_by_team_as_helper(&connection.stream),
            expected,
            "{}",
            helper.display()
        );
        let _ = child.kill();
        let _ = child.wait();
        listener.close();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_server_that_could_not_listen_lets_the_next_start_try_again() {
    let _serial = super::tests_serial().await;
    let wait_until_stopped = || async {
        for _ in 0..100 {
            if super::running().lock().unwrap().is_none() {
                return;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
        panic!("still marked running");
    };
    // It ends at once, as when the socket can't be had.
    super::start_serving(|_stopped| async {});
    wait_until_stopped().await;

    let (served, serving) = std::sync::mpsc::channel();
    super::start_serving(move |mut stopped| async move {
        served.send(()).unwrap();
        let _ = stopped.changed().await;
    });
    serving
        .recv_timeout(std::time::Duration::from_secs(5))
        .expect("started again");
    // A stop and a start, as before.
    super::stop();
    wait_until_stopped().await;
    let (served, serving) = std::sync::mpsc::channel();
    super::start_serving(move |mut stopped| async move {
        served.send(()).unwrap();
        let _ = stopped.changed().await;
    });
    serving
        .recv_timeout(std::time::Duration::from_secs(5))
        .expect("started after a stop");
    super::stop();
    wait_until_stopped().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_server_ending_after_a_newer_one_started_leaves_it_running() {
    let _serial = super::tests_serial().await;
    // The old server takes its time to end after the stop.
    let (release, released) = tokio::sync::oneshot::channel::<()>();
    let (ended, old_ended) = std::sync::mpsc::channel();
    super::start_serving(move |_stopped| async move {
        let _ = released.await;
        ended.send(()).unwrap();
    });
    super::stop();
    let (served, serving) = std::sync::mpsc::channel();
    super::start_serving(move |mut stopped| async move {
        served.send(()).unwrap();
        let _ = stopped.changed().await;
    });
    serving
        .recv_timeout(std::time::Duration::from_secs(5))
        .expect("the new one started");
    let newer = super::running().lock().unwrap().as_ref().map(|r| r.started);
    assert!(newer.is_some());

    release.send(()).unwrap();
    old_ended
        .recv_timeout(std::time::Duration::from_secs(5))
        .expect("the old one ended");
    for _ in 0..25 {
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        let now = super::running().lock().unwrap().as_ref().map(|r| r.started);
        assert_eq!(now, newer, "the new one is still marked running");
    }
    super::stop();
}

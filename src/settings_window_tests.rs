//! The Settings window, driven as a user does from the keyboard (`settings_keys`): opened
//! with ⌘, from the app, its sections stepped through, its controls focused and pressed.

use super::*;
use crate::app::app_tests::{launched_with, sent, server_with, undo_time, wait, write_new};
use gpui::{VisualTestContext, WindowHandle};

/// ⌘, in the app's window: the Settings window.
fn open_settings(
    nimbra: &Entity<Nimbra>,
    cx: &mut VisualTestContext,
) -> WindowHandle<SettingsWindow> {
    cx.simulate_keystrokes("cmd-,");
    cx.run_until_parked();
    nimbra
        .read_with(cx, |nimbra, _| nimbra.settings_window)
        .expect("the Settings window opens")
}

/// Keys pressed in the Settings window.
fn keys(settings: WindowHandle<SettingsWindow>, cx: &mut VisualTestContext, keys: &str) {
    cx.cx.simulate_keystrokes(settings.into(), keys);
    cx.run_until_parked();
}

/// The section shown.
fn section(settings: WindowHandle<SettingsWindow>, cx: &mut VisualTestContext) -> SharedString {
    settings
        .read_with(cx, |settings, _| settings.tab.label())
        .expect("the Settings window is open")
}

/// The control `id` focused, as Tab would leave it, then `key` pressed and let go. GPUI
/// presses a focused control as Return or Space comes back up, and test keystrokes only
/// go down.
fn press(
    settings: WindowHandle<SettingsWindow>,
    cx: &mut VisualTestContext,
    id: &'static str,
    key: &'static str,
) {
    settings
        .update(cx, |settings, window, cx| {
            let focus = settings.stops.handle(id, cx);
            window.focus(&focus, cx);
        })
        .expect("the Settings window is open");
    cx.run_until_parked();
    keys(settings, cx, key);
    let up = gpui::KeyUpEvent {
        keystroke: gpui::Keystroke::parse(key).expect("a key"),
    };
    cx.cx
        .update_window(settings.into(), |_, window, cx| {
            window.dispatch_event(gpui::PlatformInput::KeyUp(up), cx);
        })
        .expect("the Settings window is open");
    cx.run_until_parked();
}

/// The settings saved on disk.
fn saved() -> crate::settings::Settings {
    crate::settings::flush();
    crate::settings::load()
}

#[test]
fn every_section_opens_in_turn() {
    let mut app = gpui::TestAppContext::single();
    let (_one, _, nimbra, cx) = launched_with(&mut app, &[server_with("me@work.example", "w1")]);
    let settings = open_settings(&nimbra, cx);
    let mut seen = vec![section(settings, cx)];
    // The next page's key on each system (`settings_keys.rs`).
    let next = if cfg!(target_os = "macos") {
        "cmd-]"
    } else {
        "ctrl-tab"
    };
    for _ in 1..Tab::ALL.len() {
        keys(settings, cx, next);
        seen.push(section(settings, cx));
    }
    let all: Vec<SharedString> = Tab::ALL.iter().map(|tab| tab.label()).collect();
    assert_eq!(seen, all);
}

#[test]
fn a_choice_moved_with_the_arrow_keys_is_saved() {
    let mut app = gpui::TestAppContext::single();
    let (_one, _, nimbra, cx) = launched_with(&mut app, &[server_with("me@work.example", "w1")]);
    let every = |cx: &mut VisualTestContext| nimbra.read_with(cx, |n, _| n.settings.check_every);
    assert_eq!(every(cx), 30);
    let settings = open_settings(&nimbra, cx);
    // General › Check for new mail every: from 30 seconds to the next option, a minute.
    press(settings, cx, "every", "right");
    assert_eq!((every(cx), saved().check_every), (60, 60));
}

#[test]
fn with_the_attachment_reminder_off_a_message_that_mentions_one_is_sent() {
    let work = server_with("me@work.example", "w1");
    let mut app = gpui::TestAppContext::single();
    let (_one, _, nimbra, cx) = launched_with(&mut app, std::slice::from_ref(&work));
    let settings = open_settings(&nimbra, cx);
    // Composing › Remind me of attachments: off, with Space.
    keys(settings, cx, "cmd-5");
    assert_eq!(section(settings, cx), Tab::Composing.label());
    press(settings, cx, "attachment-reminder", "space");
    let on = nimbra.read_with(cx, |nimbra, _| nimbra.settings.attachment_reminder);
    assert_eq!((on, saved().attachment_reminder), (false, false));
    // Back in the app's window, a message that says it has a file, without one.
    cx.update(|window, _| window.activate_window());
    write_new(cx, "mira@example.com", "Lunch", "The menu is attached");
    cx.simulate_keystrokes("cmd-enter");
    cx.run_until_parked();
    let undo = undo_time(&nimbra, cx);
    wait(cx, undo);
    assert_eq!(
        sent(&work),
        [(
            "mira@example.com".to_string(),
            "Lunch".to_string(),
            "The menu is attached".to_string()
        )]
    );
}

/// What Settings › General › Backup says under its buttons.
fn backup_note(
    settings: WindowHandle<SettingsWindow>,
    cx: &mut VisualTestContext,
) -> Option<String> {
    settings
        .read_with(cx, |settings, _| {
            settings.backup_note.as_ref().map(|n| n.to_string())
        })
        .expect("the Settings window is open")
}

#[test]
fn a_backup_exported_and_imported_brings_the_settings_back() {
    let mut app = gpui::TestAppContext::single();
    let (_one, _, nimbra, cx) = launched_with(&mut app, &[server_with("me@work.example", "w1")]);
    let every = |cx: &mut VisualTestContext| nimbra.read_with(cx, |n, _| n.settings.check_every);
    let settings = open_settings(&nimbra, cx);
    let file = crate::folders::data()
        .expect("the tests' folder")
        .join(nimbra_core::backup::FILE_NAME);
    // Export…, saved where the Save dialog says.
    press(settings, cx, "backup-export", "space");
    let saved_to = file.clone();
    cx.simulate_new_path_selection(move |_| Some(saved_to));
    cx.run_until_parked();
    assert!(file.exists());
    assert_eq!(
        backup_note(settings, cx),
        Some(
            t!(
                "settings-backup-saved",
                name = nimbra_core::backup::FILE_NAME
            )
            .to_string()
        )
    );
    // A setting changed since.
    press(settings, cx, "every", "right");
    assert_eq!(every(cx), 60);
    // Import…, the file picked in the Open dialog, and Return in "Replace your settings?".
    press(settings, cx, "backup-import", "space");
    let picked = file.clone();
    cx.simulate_path_prompt_response(move |_| Some(vec![picked]));
    cx.run_until_parked();
    let asked = settings
        .read_with(cx, |settings, _| settings.confirm_import.is_some())
        .expect("the Settings window is open");
    assert!(asked, "the import asks first");
    keys(settings, cx, "enter");
    assert_eq!((every(cx), saved().check_every), (30, 30));
    assert!(
        backup_note(settings, cx).is_some(),
        "it says what was imported"
    );
}

#[test]
fn a_key_typed_for_a_shortcut_works_in_the_app() {
    let mut app = gpui::TestAppContext::single();
    let (_one, _, nimbra, cx) = launched_with(&mut app, &[server_with("me@work.example", "w1")]);
    let settings = open_settings(&nimbra, cx);
    // Shortcuts › Mark done: its keys pressed, then Y typed, which waits a moment for a
    // second key (G then I is one key) before it is taken.
    keys(settings, cx, "cmd-9");
    assert_eq!(section(settings, cx), Tab::Shortcuts.label());
    press(settings, cx, "sc-keys-mark-done", "space");
    keys(settings, cx, "y");
    cx.executor()
        .advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();
    assert_eq!(
        crate::shortcuts::current().get("mark-done").cloned(),
        Some(vec!["y".to_string()])
    );
    // In the app's window, Y marks the open thread done, and E no longer does.
    cx.update(|window, _| window.activate_window());
    crate::app::app_tests::open_the_top(cx);
    let rows = |cx: &mut VisualTestContext| nimbra.read_with(cx, |n, _| n.visible().len());
    cx.simulate_keystrokes("e");
    cx.run_until_parked();
    assert_eq!(rows(cx), 1);
    cx.simulate_keystrokes("y");
    cx.run_until_parked();
    assert_eq!(rows(cx), 0);
}

#[test]
fn leaving_settings_while_a_key_is_being_typed_gives_the_app_its_keys_back() {
    let mut app = gpui::TestAppContext::single();
    let (_one, _, nimbra, cx) = launched_with(&mut app, &[server_with("me@work.example", "w1")]);
    let settings = open_settings(&nimbra, cx);
    // In front, as it is once opened.
    cx.cx
        .update_window(settings.into(), |_, window, _| window.activate_window())
        .expect("the Settings window is open");
    cx.run_until_parked();
    // Shortcuts › Mark done: its keys pressed, waiting for a key to be typed.
    keys(settings, cx, "cmd-9");
    press(settings, cx, "sc-keys-mark-done", "space");
    let typing = |cx: &mut VisualTestContext| {
        settings
            .read_with(cx, |settings, _| settings.record.is_some())
            .expect("the Settings window is open")
    };
    assert!(typing(cx));
    // The app's window clicked instead: no key is typed, and E marks the open thread done.
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    assert!(
        !typing(cx),
        "typing a key ended as Settings went to the back"
    );
    crate::app::app_tests::open_the_top(cx);
    cx.simulate_keystrokes("e");
    cx.run_until_parked();
    assert_eq!(nimbra.read_with(cx, |n, _| n.visible().len()), 0);
}

/// Composing, with a new signature for the account holding `html`.
fn a_signature(
    settings: WindowHandle<SettingsWindow>,
    cx: &mut VisualTestContext,
    html: &str,
) -> String {
    keys(settings, cx, "cmd-5");
    let html = html.to_string();
    settings
        .update(cx, |settings, _, cx| {
            settings.new_signature(cx);
            let id = settings.sig_editing(cx).expect("a signature").id;
            settings.change_signature(&id, cx, |s| s.html = html);
            id
        })
        .expect("the Settings window is open")
}

/// Signature `id` as saved.
fn signature_html(nimbra: &Entity<Nimbra>, cx: &mut VisualTestContext, id: &str) -> String {
    nimbra.read_with(cx, |n, _| {
        n.settings
            .signature(id)
            .expect("the signature")
            .html
            .clone()
    })
}

#[test]
fn a_signature_from_writing_help_takes_the_old_ones_place_and_undo_brings_it_back() {
    let mut app = gpui::TestAppContext::single();
    let (_one, _, nimbra, cx) = launched_with(&mut app, &[server_with("me@work.example", "w1")]);
    let settings = open_settings(&nimbra, cx);
    let old = "<div><b>Mira</b></div>";
    let id = a_signature(settings, cx, old);
    // What the model wrote, as `prompt::signature_html` leaves it: a table, which the Text
    // editor can't hold, so it shows in the Preview.
    let made = "<table><tbody><tr><td>Mira Kovač</td><td>riangle.com</td></tr></tbody></table>";
    settings
        .update(cx, |settings, _, cx| {
            let signature = settings.sig_editing(cx).expect("a signature");
            settings.open_sig_ai(signature, cx);
            settings.sig_ai_apply(&id, made.to_string(), "two columns".to_string(), cx);
        })
        .expect("the Settings window is open");
    cx.run_until_parked();
    assert_eq!(signature_html(&nimbra, cx, &id), made);
    let (open, mode, undo) = settings
        .read_with(cx, |s, _| {
            (s.sig_ai.is_some(), s.sig_mode, s.sig_ai_can_undo(&id))
        })
        .expect("the Settings window is open");
    assert_eq!((open, mode, undo), (false, SigMode::Preview, true));
    // Undo, from the keyboard: the one before, back in the Text editor.
    press(settings, cx, "sig-ai-undo", "space");
    assert_eq!(signature_html(&nimbra, cx, &id), old);
    let (mode, undo) = settings
        .read_with(cx, |s, _| (s.sig_mode, s.sig_ai_can_undo(&id)))
        .expect("the Settings window is open");
    assert_eq!((mode, undo), (SigMode::Text, false));
}

#[test]
fn a_signature_edited_by_hand_after_writing_help_keeps_the_edit() {
    let mut app = gpui::TestAppContext::single();
    let (_one, _, nimbra, cx) = launched_with(&mut app, &[server_with("me@work.example", "w1")]);
    let settings = open_settings(&nimbra, cx);
    let id = a_signature(settings, cx, "<div>Mira</div>");
    settings
        .update(cx, |settings, _, cx| {
            settings.sig_ai_apply(
                &id,
                "<div>Mira Kovač</div>".to_string(),
                "full name".to_string(),
                cx,
            );
            // Then changed in the HTML editor: Undo would lose that, so it goes.
            settings.sig_ai_edited(&id);
        })
        .expect("the Settings window is open");
    let undo = settings
        .read_with(cx, |s, _| s.sig_ai_can_undo(&id))
        .expect("the Settings window is open");
    assert!(!undo);
}

#[test]
fn escape_closes_writing_help_and_stops_what_it_asked() {
    let mut app = gpui::TestAppContext::single();
    let (_one, _, nimbra, cx) = launched_with(&mut app, &[server_with("me@work.example", "w1")]);
    let settings = open_settings(&nimbra, cx);
    a_signature(settings, cx, "<div>Mira</div>");
    let cancel = crate::ai::model::Cancel::new();
    let asked = cancel.clone();
    settings
        .update(cx, move |settings, _, cx| {
            let signature = settings.sig_editing(cx).expect("a signature");
            settings.open_sig_ai(signature, cx);
            // As if asked: the request on its way.
            if let Some(chat) = &mut settings.sig_ai {
                chat.state =
                    settings_signature_ai::SigAiState::Running(crate::ai::StopOnDrop(asked));
            }
        })
        .expect("the Settings window is open");
    cx.run_until_parked();
    keys(settings, cx, "escape");
    let open = settings
        .read_with(cx, |s, _| s.sig_ai.is_some())
        .expect("the Settings window is open");
    assert!(!open, "Escape closes the chat, not the window");
    assert!(cancel.is_cancelled());
    assert!(nimbra.read_with(cx, |n, _| n.settings_window.is_some()));
}

#[test]
fn return_with_nothing_asked_asks_nothing() {
    let mut app = gpui::TestAppContext::single();
    let (_one, _, nimbra, cx) = launched_with(&mut app, &[server_with("me@work.example", "w1")]);
    let settings = open_settings(&nimbra, cx);
    a_signature(settings, cx, "<div>Mira</div>");
    settings
        .update(cx, |settings, _, cx| {
            let signature = settings.sig_editing(cx).expect("a signature");
            settings.open_sig_ai(signature, cx);
        })
        .expect("the Settings window is open");
    cx.run_until_parked();
    keys(settings, cx, "space space enter");
    let asking = settings
        .read_with(cx, |s, _| {
            s.sig_ai
                .as_ref()
                .is_some_and(|chat| matches!(chat.state, settings_signature_ai::SigAiState::Asking))
        })
        .expect("the Settings window is open");
    assert!(asking);
}

#[test]
fn a_signature_asked_for_streams_in_cleaned_and_takes_the_old_ones_place() {
    // The model's answer, with what no signature keeps: a script and an onclick.
    let answer = "Here it is:\n```html\n<table role=\"presentation\"><tr><td><b>Mira Kovač</b><script>alert(1)</script></td><td><a href=\"https://riangle.com\" onclick=\"steal()\">riangle.com</a></td></tr></table>\n```";
    let server = crate::ai::loopback::Loopback::start(move |_| {
        crate::ai::loopback::Answer::Stream(
            answer.split_inclusive(' ').map(str::to_string).collect(),
        )
    });
    let mut app = gpui::TestAppContext::single();
    let (_one, _, nimbra, cx) = launched_with(&mut app, &[server_with("me@work.example", "w1")]);
    let _ai = crate::ai::loopback::LocalAi::on(&server);
    let settings = open_settings(&nimbra, cx);
    let old = "<div><b>Mira</b></div>";
    let id = a_signature(settings, cx, old);
    // The toolbar's sparkles, from the keyboard, then what the user wants and Return.
    press(settings, cx, "sig-ai-open", "space");
    keys(settings, cx, "t w o space c o l u m n s enter");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while signature_html(&nimbra, cx, &id) == old {
        assert!(
            std::time::Instant::now() < deadline,
            "the signature never came"
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
        cx.run_until_parked();
    }
    let html = signature_html(&nimbra, cx, &id);
    assert!(
        html.contains("Mira Kovač") && html.contains("https://riangle.com"),
        "{html}"
    );
    assert!(
        !html.contains("script") && !html.contains("onclick") && !html.contains("```"),
        "{html}"
    );
    let asked = &server.asked()[0].body;
    assert!(
        asked.contains("two columns") && asked.contains("<b>Mira</b>"),
        "{asked}"
    );
    // The chat closed on the new signature, and remembers the ask for the next one.
    let (open, undo) = settings
        .read_with(cx, |s, _| (s.sig_ai.is_some(), s.sig_ai_can_undo(&id)))
        .expect("the Settings window is open");
    assert_eq!((open, undo), (false, true));
}

/// Settings › Accounts on the page of the account shown, drawn.
fn account_page(
    nimbra: &Entity<Nimbra>,
    cx: &mut VisualTestContext,
) -> WindowHandle<SettingsWindow> {
    let id = nimbra.read_with(cx, |n, _| n.account_id.clone());
    nimbra.update(cx, |n, cx| n.open_account_page(id, cx));
    cx.run_until_parked();
    let settings = nimbra
        .read_with(cx, |nimbra, _| nimbra.settings_window)
        .expect("the Settings window opens");
    settings
        .update(cx, |_, _, cx| cx.notify())
        .expect("the Settings window is open");
    cx.run_until_parked();
    settings
}

/// `address` typed in Shared mailboxes, and Return.
fn add_shared(settings: WindowHandle<SettingsWindow>, cx: &mut VisualTestContext, address: &str) {
    let address = address.to_string();
    settings
        .update(cx, |settings, window, cx| {
            settings
                .shared_address
                .update(cx, |input, cx| input.set(address, usize::MAX, cx));
            let focus = settings.shared_address.read(cx).focus_handle(cx);
            window.focus(&focus, cx);
        })
        .expect("the Settings window is open");
    cx.run_until_parked();
    keys(settings, cx, "enter");
}

/// The shared mailboxes of the account shown, in the app and as saved.
fn shared(nimbra: &Entity<Nimbra>, cx: &mut VisualTestContext) -> (Vec<String>, Vec<String>) {
    let id = nimbra.read_with(cx, |n, _| n.account_id.clone());
    let addresses = |account: Option<&crate::settings::AccountRef>| -> Vec<String> {
        account
            .map(|a| {
                a.shared_mailboxes
                    .iter()
                    .map(|m| m.address.clone())
                    .collect()
            })
            .unwrap_or_default()
    };
    let shown = nimbra.read_with(cx, |n, _| {
        addresses(n.settings.accounts.iter().find(|a| a.id == id))
    });
    let saved = saved();
    (shown, addresses(saved.accounts.iter().find(|a| a.id == id)))
}

/// Why the last shared mailbox typed was not added, as the page says.
fn shared_error(
    settings: WindowHandle<SettingsWindow>,
    cx: &mut VisualTestContext,
) -> Option<String> {
    settings
        .read_with(cx, |s, _| s.shared_error.as_ref().map(|e| e.to_string()))
        .expect("the Settings window is open")
}

#[test]
fn only_a_microsoft_accounts_page_has_shared_mailboxes() {
    let mut app = gpui::TestAppContext::single();
    let (_one, ids, nimbra, cx) = launched_with(&mut app, &[server_with("me@work.example", "w1")]);
    let settings = account_page(&nimbra, cx);
    let shown_for = |cx: &mut VisualTestContext| {
        settings
            .read_with(cx, |s, _| s.shared_for.clone())
            .expect("the Settings window is open")
    };
    // An IMAP account's page has none.
    assert_eq!(shown_for(cx), None);
    crate::app::app_tests::as_microsoft(&nimbra, cx);
    settings
        .update(cx, |_, _, cx| cx.notify())
        .expect("the Settings window is open");
    cx.run_until_parked();
    assert_eq!(shown_for(cx), Some(ids[0].clone()));
}

#[test]
fn a_shared_mailbox_is_checked_then_added_and_saved() {
    let mut app = gpui::TestAppContext::single();
    let (_one, _, nimbra, cx) = launched_with(&mut app, &[server_with("me@work.example", "w1")]);
    crate::app::app_tests::as_microsoft(&nimbra, cx);
    let settings = account_page(&nimbra, cx);
    // Refused before Microsoft is asked, in the page's words.
    for (address, why) in [
        ("support", t!("errors-shared-mailbox-not-an-address")),
        ("ME@work.example", t!("errors-shared-mailbox-own-address")),
    ] {
        add_shared(settings, cx, address);
        assert_eq!(
            shared_error(settings, cx),
            Some(why.to_string()),
            "{address}"
        );
        assert_eq!(shared(&nimbra, cx), (vec![], vec![]));
    }
    // Microsoft doesn't let the user in: said under the field, and nothing is added.
    add_shared(settings, cx, "noaccess@work.example");
    let why = shared_error(settings, cx).expect("why it was not added");
    assert!(
        why.contains("noaccess@work.example") && why.contains("Full Access"),
        "{why}"
    );
    assert_eq!(shared(&nimbra, cx), (vec![], vec![]));
    // Typing again clears it.
    add_shared(settings, cx, "support@work.example");
    assert_eq!(shared_error(settings, cx), None);
    let added = vec!["support@work.example".to_string()];
    assert_eq!(shared(&nimbra, cx), (added.clone(), added.clone()));
    let (busy, left) = settings
        .read_with(cx, |s, cx| {
            (
                s.shared_checking.clone(),
                s.shared_address.read(cx).text().to_string(),
            )
        })
        .expect("the Settings window is open");
    assert_eq!((busy, left.as_str()), (None, ""), "ready for another");
    // Twice: already there.
    add_shared(settings, cx, "Support@work.example");
    assert_eq!(
        shared_error(settings, cx),
        Some(t!("errors-shared-mailbox-already-there").to_string())
    );
    assert_eq!(shared(&nimbra, cx), (added.clone(), added));
}

#[test]
fn a_shared_mailbox_removed_is_saved_without_it() {
    let mut app = gpui::TestAppContext::single();
    let (_one, _, nimbra, cx) = launched_with(&mut app, &[server_with("me@work.example", "w1")]);
    crate::app::app_tests::as_microsoft(&nimbra, cx);
    let settings = account_page(&nimbra, cx);
    add_shared(settings, cx, "support@work.example");
    add_shared(settings, cx, "billing@work.example");
    // The first one's Remove, from the keyboard.
    settings
        .update(cx, |settings, window, cx| {
            let focus = settings.stops.handle(("shared-remove", 0usize), cx);
            window.focus(&focus, cx);
        })
        .expect("the Settings window is open");
    cx.run_until_parked();
    keys(settings, cx, "space");
    let up = gpui::KeyUpEvent {
        keystroke: gpui::Keystroke::parse("space").expect("a key"),
    };
    cx.cx
        .update_window(settings.into(), |_, window, cx| {
            window.dispatch_event(gpui::PlatformInput::KeyUp(up), cx);
        })
        .expect("the Settings window is open");
    cx.run_until_parked();
    let left = vec!["billing@work.example".to_string()];
    assert_eq!(shared(&nimbra, cx), (left.clone(), left));
}

//! A conversation in a window of its own, as a user does it: `o` on a thread in the list,
//! then the same keys as in the main window, sent to that window.

use super::*;
use crate::app::app_tests::{asked_of, launched_with, open_the_top, rows, server_with};
use gpui::{VisualTestContext, WindowHandle};

/// `o` in the app's window: the open thread (the top one, if none is yet) in a window of
/// its own.
fn open_in_window(
    nimbra: &Entity<Nimbra>,
    cx: &mut VisualTestContext,
) -> WindowHandle<MessageWindow> {
    if nimbra.read_with(cx, |nimbra, _| nimbra.reader_waits()) {
        open_the_top(cx);
    }
    cx.simulate_keystrokes("o");
    cx.run_until_parked();
    nimbra
        .read_with(cx, |nimbra, _| nimbra.message_windows.last().copied())
        .expect("the thread opens in a window of its own")
}

/// Keys pressed in the thread's window, which has the keyboard, as a window just opened does.
fn keys(window: WindowHandle<MessageWindow>, cx: &mut VisualTestContext, keys: &str) {
    cx.cx
        .update_window(window.into(), |_, window, _| window.activate_window())
        .expect("the window is open");
    cx.run_until_parked();
    cx.cx.simulate_keystrokes(window.into(), keys);
    cx.run_until_parked();
}

fn is_open(window: WindowHandle<MessageWindow>, cx: &mut VisualTestContext) -> bool {
    window.read_with(cx, |_, _| ()).is_ok()
}

#[test]
fn o_opens_the_thread_in_a_window_and_again_brings_that_one_forward() {
    let mut app = gpui::TestAppContext::single();
    let (_one, _, nimbra, cx) = launched_with(&mut app, &[server_with("me@work.example", "w1")]);
    let window = open_in_window(&nimbra, cx);
    assert_eq!(
        window
            .read_with(cx, |w, _| w.key().to_string())
            .ok()
            .as_deref(),
        Some("w1")
    );
    cx.update(|window, _| window.activate_window());
    open_in_window(&nimbra, cx);
    assert_eq!(nimbra.read_with(cx, |n, _| n.message_windows.len()), 1);
}

#[test]
fn e_in_the_window_marks_the_thread_done_and_closes_it() {
    let work = server_with("me@work.example", "w1");
    let mut app = gpui::TestAppContext::single();
    let (_one, _, nimbra, cx) = launched_with(&mut app, std::slice::from_ref(&work));
    let window = open_in_window(&nimbra, cx);
    keys(window, cx, "e");
    assert_eq!(asked_of(&work, "w1"), ["Archive"]);
    assert!(rows(&nimbra, cx).is_empty());
    assert!(!is_open(window, cx));
}

#[test]
fn backspace_in_the_window_trashes_the_thread_and_closes_it() {
    let work = server_with("me@work.example", "w1");
    let mut app = gpui::TestAppContext::single();
    let (_one, _, nimbra, cx) = launched_with(&mut app, std::slice::from_ref(&work));
    let window = open_in_window(&nimbra, cx);
    keys(window, cx, "backspace");
    assert_eq!(asked_of(&work, "w1"), ["Trash"]);
    assert!(!is_open(window, cx));
}

#[test]
fn a_thread_no_longer_listed_is_still_marked_done_from_its_window() {
    let work = server_with("me@work.example", "w1");
    let mut app = gpui::TestAppContext::single();
    let (_one, _, nimbra, cx) = launched_with(&mut app, std::slice::from_ref(&work));
    let window = open_in_window(&nimbra, cx);
    // The main window moves on to Starred, which has nothing.
    cx.update(|window, _| window.activate_window());
    cx.simulate_keystrokes("g s");
    cx.run_until_parked();
    assert!(rows(&nimbra, cx).is_empty());
    keys(window, cx, "e");
    assert_eq!(asked_of(&work, "w1"), ["Archive"]);
    assert!(!is_open(window, cx));
}

#[test]
fn the_windows_star_button_stars_the_thread_and_the_window_stays() {
    let work = server_with("me@work.example", "w1");
    let mut app = gpui::TestAppContext::single();
    let (_one, _, nimbra, cx) = launched_with(&mut app, std::slice::from_ref(&work));
    let window = open_in_window(&nimbra, cx);
    // What a click on its Star button does.
    window
        .update(cx, |w, window, cx| w.star(window, cx))
        .expect("the window is open");
    cx.run_until_parked();
    assert_eq!(asked_of(&work, "w1"), ["Star"]);
    assert_eq!(rows(&nimbra, cx), ["w1+"]);
    assert!(is_open(window, cx));
}

#[test]
fn the_windows_more_button_opens_its_menu_saying_what_the_window_shows() {
    let mut app = gpui::TestAppContext::single();
    let (_one, _, nimbra, cx) = launched_with(&mut app, &[server_with("me@work.example", "w1")]);
    let window = open_in_window(&nimbra, cx);
    // What a click on its ⋯ does, from inside the window's own update.
    window
        .update(cx, |w, window, cx| {
            w.original = true;
            w.on_thread(window, cx, |n, window, cx| {
                n.toggle_menu(menus::Menu::More, window, cx)
            })
        })
        .expect("the window is open");
    cx.run_until_parked();
    assert_eq!(nimbra.read_with(cx, |n, _| n.more_original), Some(true));
}

#[test]
fn s_in_the_window_stars_the_thread_and_the_window_stays() {
    let work = server_with("me@work.example", "w1");
    let mut app = gpui::TestAppContext::single();
    let (_one, _, nimbra, cx) = launched_with(&mut app, std::slice::from_ref(&work));
    let window = open_in_window(&nimbra, cx);
    keys(window, cx, "s");
    assert_eq!(asked_of(&work, "w1"), ["Star"]);
    assert_eq!(rows(&nimbra, cx), ["w1+"]);
    assert!(is_open(window, cx));
}

#[test]
fn u_in_the_window_marks_the_thread_unread_and_the_window_stays() {
    let work = server_with("me@work.example", "w1");
    let mut app = gpui::TestAppContext::single();
    let (_one, _, nimbra, cx) = launched_with(&mut app, std::slice::from_ref(&work));
    let window = open_in_window(&nimbra, cx);
    keys(window, cx, "u");
    assert_eq!(asked_of(&work, "w1"), ["MarkUnread"]);
    assert_eq!(rows(&nimbra, cx), ["w1*"]);
    assert!(is_open(window, cx));
}

#[test]
fn u_in_the_window_of_a_thread_no_longer_listed_marks_it_unread_by_its_id() {
    let work = server_with("me@work.example", "w1");
    let mut app = gpui::TestAppContext::single();
    let (_one, _, nimbra, cx) = launched_with(&mut app, std::slice::from_ref(&work));
    let window = open_in_window(&nimbra, cx);
    // The main window moves on to Starred, which has nothing.
    cx.update(|window, _| window.activate_window());
    cx.simulate_keystrokes("g s");
    cx.run_until_parked();
    keys(window, cx, "u");
    assert_eq!(asked_of(&work, "w1"), ["MarkUnread"]);
    assert!(is_open(window, cx));
}

#[test]
fn r_in_the_window_writes_the_reply_there_not_in_the_main_window() {
    let mut app = gpui::TestAppContext::single();
    let (_one, _, nimbra, cx) = launched_with(&mut app, &[server_with("me@work.example", "w1")]);
    let window = open_in_window(&nimbra, cx);
    keys(window, cx, "r");
    let reply = nimbra.read_with(cx, |n, cx| {
        let composer = n.compose.as_ref()?;
        let outgoing = composer.outgoing(cx);
        Some((n.compose_host, outgoing.to, outgoing.subject))
    });
    assert_eq!(
        reply,
        Some((
            Some(window.into()),
            "w1@example.com".to_string(),
            "Re: Subject w1".to_string()
        ))
    );
    // The main window, with the keyboard back, has no composer of its own.
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    assert!(nimbra.read_with(cx, |n, _| n.compose.is_none()));
}

#[test]
fn cmd_w_closes_the_window_and_the_thread_stays() {
    let work = server_with("me@work.example", "w1");
    let mut app = gpui::TestAppContext::single();
    let (_one, _, nimbra, cx) = launched_with(&mut app, std::slice::from_ref(&work));
    let window = open_in_window(&nimbra, cx);
    keys(window, cx, "secondary-w");
    assert!(!is_open(window, cx));
    assert!(asked_of(&work, "w1").is_empty());
    assert_eq!(rows(&nimbra, cx), ["w1"]);
}

#[test]
fn a_link_to_an_email_opens_its_conversation_in_a_window_of_its_own() {
    let mut app = gpui::TestAppContext::single();
    let fake = server_with("me@work.example", "w0");
    let mut linked = nimbra_core::testing::Fake::thread("w1", &["INBOX"], 2_000);
    linked.message_ids = vec!["<first@x.test>".into(), "<w1@x.test>".into()];
    fake.add(linked);
    let (_one, _, nimbra, cx) = launched_with(&mut app, &[fake]);
    // From another app (a to-do, a note): its conversation, by any of its emails.
    nimbra.update(cx, |n, cx| {
        n.open_message_link("nimbra://message/%3Cfirst%40x.test%3E", cx)
    });
    cx.run_until_parked();
    let opened = nimbra
        .read_with(cx, |n, _| n.message_windows.last().copied())
        .expect("the conversation opens in a window of its own");
    assert_eq!(
        opened.read_with(cx, |w, _| w.key().to_string()).unwrap(),
        "w1"
    );
    // In no account: said, and nothing opens. Nor does a link this version can't read.
    for (link, said) in [
        (
            "nimbra://message/%3Cnobody%40x.test%3E",
            t!("system-link-not-found"),
        ),
        ("nimbra://thread/w1", t!("system-link-not-understood")),
    ] {
        nimbra.update(cx, |n, cx| n.open_message_link(link, cx));
        cx.run_until_parked();
        nimbra.read_with(cx, |n, _| {
            assert_eq!(n.message_windows.len(), 1, "{link}");
            assert_eq!(n.notice.as_ref(), Some(&said), "{link}");
        });
    }
}

#[test]
fn an_answer_in_the_window_takes_the_place_of_its_reply_there_and_the_main_windows_stays() {
    let mut app = gpui::TestAppContext::single();
    let (_one, _, nimbra, cx) = launched_with(&mut app, &[server_with("me@work.example", "w1")]);
    let window = open_in_window(&nimbra, cx);
    keys(window, cx, "r");
    cx.cx.simulate_input(window.into(), "About w1");
    cx.run_until_parked();
    // A new message written in the main window meanwhile.
    cx.update(|window, _| window.activate_window());
    cx.run_until_parked();
    cx.simulate_keystrokes("c");
    cx.simulate_input("mira@example.com");
    cx.run_until_parked();
    // Forward in the message window, its reply open there.
    cx.cx
        .update_window(window.into(), |_, window, _| window.activate_window())
        .expect("the window is open");
    cx.run_until_parked();
    window
        .update(cx, |w, window, cx| {
            w.reply(ComposeKind::Forward, window, cx)
        })
        .expect("the window is open");
    cx.run_until_parked();
    let mut written = |key: Option<gpui::AnyWindowHandle>| {
        nimbra.update(cx, |n, cx| {
            n.on_desk(key, cx, |n, cx| {
                n.compose.as_ref().map(|c| {
                    let out = c.outgoing(cx);
                    (out.to, out.subject)
                })
            })
        })
    };
    assert_eq!(
        written(Some(window.into())),
        Some((String::new(), "Fwd: Subject w1".to_string())),
        "the forward in the window"
    );
    assert_eq!(
        written(None),
        Some(("mira@example.com".to_string(), String::new())),
        "the main window's message as it was"
    );
}

#[test]
fn a_thread_is_known_by_its_key_without_making_one() {
    let row = |id: Option<&str>, subject: &str| {
        Mail::from(nimbra_core::listing::Row {
            id: id.map(str::to_string),
            subject: subject.into(),
            ..Default::default()
        })
    };
    for mail in [row(Some("t1"), "Lunch"), row(None, "Lunch")] {
        for key in ["t1", "Lunch", "t2"] {
            assert_eq!(has_key(&mail, key), key_of(&mail) == key, "{key}");
        }
    }
}

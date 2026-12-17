//! The list keeps its place: a check for new mail, whenever it comes, neither shortens the
//! list as far as it was scrolled nor moves what is on screen (in GPUI's test app, with
//! servers in memory, as `app_tests`).

use super::app_tests::{launched_after, launched_with, left_on_all_inboxes, rows};
use super::*;
use nimbra_core::testing::Fake;

/// A server with `count` conversations in the inbox, a minute apart: `{name}0` the newest.
fn inbox_of(email: &str, name: &str, count: usize) -> Arc<Fake> {
    let fake = Fake::new(email);
    let now = chrono::Utc::now().timestamp_millis();
    for i in 0..count {
        let at = now - (i as i64 + 1) * 60_000;
        fake.add(Fake::thread(&format!("{name}{i}"), &["INBOX"], at));
    }
    fake
}

/// `{name}0` to `{name}{count - 1}`.
fn named(name: &str, count: usize) -> Vec<String> {
    (0..count).map(|i| format!("{name}{i}")).collect()
}

/// New mail, which the change feed tells of.
fn arrives(fake: &Fake, id: &str) {
    let now = chrono::Utc::now().timestamp_millis();
    fake.add(Fake::thread(id, &["INBOX"], now));
    fake.changes.lock().unwrap().threads = vec![id.to_string()];
}

/// Loads pages until at least `count` conversations are listed.
fn list_down_to(nimbra: &Entity<Nimbra>, cx: &mut gpui::VisualTestContext, count: usize) {
    for _ in 0..200 {
        if rows(nimbra, cx).len() >= count {
            return;
        }
        nimbra.update(cx, |nimbra, cx| nimbra.load_more(cx));
        cx.run_until_parked();
    }
    panic!("only {} listed", rows(nimbra, cx).len());
}

fn check(nimbra: &Entity<Nimbra>, cx: &mut gpui::VisualTestContext) {
    nimbra.update(cx, |nimbra, cx| nimbra.refresh(cx));
    cx.run_until_parked();
}

#[test]
fn a_check_keeps_a_long_list_as_far_as_it_was_scrolled() {
    let fake = inbox_of("me@example.com", "t", 900);
    let mut app = gpui::TestAppContext::single();
    let (_one, _, nimbra, cx) = launched_with(&mut app, std::slice::from_ref(&fake));
    list_down_to(&nimbra, cx, 600);
    let listed = rows(&nimbra, cx);
    check(&nimbra, cx);
    assert_eq!(rows(&nimbra, cx).len(), listed.len());
    assert_eq!(rows(&nimbra, cx), listed);
    // The next pages go on from there, with no gap and nothing twice.
    list_down_to(&nimbra, cx, 900);
    assert_eq!(rows(&nimbra, cx), named("t", 900));
}

#[test]
fn a_check_takes_out_what_is_gone_however_far_down() {
    let fake = inbox_of("me@example.com", "t", 900);
    let mut app = gpui::TestAppContext::single();
    let (_one, _, nimbra, cx) = launched_with(&mut app, std::slice::from_ref(&fake));
    list_down_to(&nimbra, cx, 600);
    let listed = rows(&nimbra, cx);
    fake.threads.lock().unwrap().retain(|t| t.id != "t550");
    fake.changes.lock().unwrap().threads = vec!["t550".to_string()];
    check(&nimbra, cx);
    let now = rows(&nimbra, cx);
    assert!(!now.contains(&"t550".to_string()));
    assert!(now.len() >= listed.len() - 1, "{}", now.len());
}

#[test]
fn a_page_that_comes_while_a_check_is_on_its_way_stays() {
    let fake = inbox_of("me@example.com", "t", 400);
    let mut app = gpui::TestAppContext::single();
    let (_one, _, nimbra, cx) = launched_with(&mut app, std::slice::from_ref(&fake));
    list_down_to(&nimbra, cx, 100);
    let before = rows(&nimbra, cx).len();
    // The check has read the list as deep as it was; the page is in before its answer.
    nimbra.update(cx, |nimbra, cx| {
        nimbra.refresh(cx);
        assert!(nimbra.fetching());
        nimbra.load_more(cx);
        assert!(nimbra.loading_more);
    });
    cx.run_until_parked();
    let listed = rows(&nimbra, cx);
    assert!(listed.len() > before, "{} of {before}", listed.len());
    assert_eq!(listed, named("t", listed.len()));
    list_down_to(&nimbra, cx, 400);
    assert_eq!(rows(&nimbra, cx), named("t", 400));
}

/// Where conversation `id`'s row is on screen, from the top of the list's view.
fn on_screen(nimbra: &Entity<Nimbra>, cx: &mut gpui::VisualTestContext, id: &str) -> f32 {
    nimbra.read_with(cx, |nimbra, _| {
        let slots = nimbra.list_slots(&nimbra.visible());
        let k = slots
            .iter()
            .position(|s| {
                matches!(*s, super::list::Slot::Row(i) if nimbra.mails[i].id.as_deref() == Some(id))
            })
            .expect("listed");
        super::list::slot_top(&slots, k, nimbra.row_text().height())
            + from_screen(nimbra.list_scroll.offset().y)
    })
}

#[test]
fn new_mail_above_moves_nothing_on_screen_unless_at_the_top() {
    let fake = inbox_of("me@example.com", "t", 300);
    let mut app = gpui::TestAppContext::single();
    let (_one, _, nimbra, cx) = launched_with(&mut app, std::slice::from_ref(&fake));
    list_down_to(&nimbra, cx, 200);
    let scroll = |nimbra: &Entity<Nimbra>, cx: &mut gpui::VisualTestContext| {
        nimbra.read_with(cx, |nimbra, _| from_screen(nimbra.list_scroll.offset().y))
    };
    // At the top, it shows there.
    assert!(nimbra.read_with(cx, |nimbra, _| nimbra.list_laid_out()));
    arrives(&fake, "n1");
    check(&nimbra, cx);
    assert_eq!(rows(&nimbra, cx)[0], "n1");
    assert_eq!(scroll(&nimbra, cx), 0.);
    // Further down, the rows on screen stay where they are.
    nimbra.update(cx, |nimbra, cx| {
        let row_h = nimbra.row_text().height();
        let to = gpui::point(px(0.), to_screen(-60. * row_h));
        nimbra.list_scroll.set_offset(to);
        cx.notify();
    });
    cx.run_until_parked();
    let before = on_screen(&nimbra, cx, "t62");
    arrives(&fake, "n2");
    check(&nimbra, cx);
    assert_eq!(rows(&nimbra, cx)[0], "n2");
    let after = on_screen(&nimbra, cx, "t62");
    assert!((after - before).abs() < 1., "from {before} to {after}");
    // Nor without the kept mail, where the change feed is put into the list itself.
    nimbra.update(cx, |nimbra, _| {
        nimbra.dbs.clear();
        let record = nimbra.record_for(nimbra.mailbox);
        nimbra.synced_to.insert(record, "1".into());
        nimbra.paged.insert(nimbra.mailbox);
    });
    arrives(&fake, "n3");
    check(&nimbra, cx);
    assert_eq!(rows(&nimbra, cx)[0], "n3");
    let after = on_screen(&nimbra, cx, "t62");
    assert!((after - before).abs() < 1., "from {before} to {after}");
}

#[test]
fn a_check_keeps_all_inboxes_as_far_as_they_were_scrolled() {
    let work = inbox_of("me@work.example", "w", 800);
    let home = inbox_of("me@home.example", "h", 800);
    let mut app = gpui::TestAppContext::single();
    let (_one, _, nimbra, cx) =
        launched_after(&mut app, &[work, home], |ids| left_on_all_inboxes(&ids[0]));
    assert_eq!(nimbra.read_with(cx, |n, _| n.mailbox), View::ALL_INBOXES);
    list_down_to(&nimbra, cx, 1200);
    let of = |listed: &[String], name: &str| {
        listed
            .iter()
            .filter(|id| id.starts_with(name))
            .cloned()
            .collect::<Vec<_>>()
    };
    let listed = rows(&nimbra, cx);
    check(&nimbra, cx);
    let now = rows(&nimbra, cx);
    assert!(
        now.len() >= listed.len(),
        "{} of {}",
        now.len(),
        listed.len()
    );
    list_down_to(&nimbra, cx, 1600);
    let all = rows(&nimbra, cx);
    assert_eq!(of(&all, "w"), named("w", 800));
    assert_eq!(of(&all, "h"), named("h", 800));
}

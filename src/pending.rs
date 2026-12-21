//! What a change here does to mailboxes other than the one on screen, before their own
//! listing shows it: a thread starred shows in Starred at once, one moved to Trash or
//! Spam, archived or labelled shows there, and goes from where it left.
//!
//! A mailbox is shown from memory, from its store or freshly listed, and any of those can
//! be from before the change. So the changes are kept here and applied to each of them
//! (`apply`), until a fresh listing agrees with one or a while has passed.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use crate::data::Mail;
use crate::mail::View;

/// How long a change is applied for, at most: the listing has caught up long before.
const KEPT: Duration = Duration::from_secs(120);

/// A change, by the mailbox it is in or out of (its `base`: one account's Starred, or
/// every one's), the account and the thread. One each: a later change replaces it.
type Key = (View, String, String);

struct Entry {
    /// The thread as it is now, when it went in; `None` when it went out. As `reflect`
    /// gives it: without its messages' text and HTML, which opening it reads again.
    mail: Option<Mail>,
    at: Instant,
    /// When it was made among the others, so they are applied in that order.
    order: u64,
}

#[derive(Default)]
pub struct Pending {
    entries: HashMap<Key, Entry>,
    made: u64,
}

impl Pending {
    fn put(&mut self, view: View, account: &str, thread: String, mail: Option<Mail>) {
        self.made += 1;
        self.entries.insert(
            (view.base(), account.to_string(), thread),
            Entry {
                mail,
                at: Instant::now(),
                order: self.made,
            },
        );
    }

    /// `mail` (of `account`) is now in `view`.
    pub fn add(&mut self, view: View, account: &str, mail: &Mail) {
        let Some(thread) = mail.id.clone() else {
            return;
        };
        self.put(view, account, thread, Some(mail.clone()));
    }

    /// The thread (of `account`) is no longer in `view`.
    pub fn remove(&mut self, view: View, account: &str, thread: &str) {
        self.put(view, account, thread.to_string(), None);
    }

    /// The thread `from` (of `account`) is `to` now (a draft Gmail moved to another thread
    /// as it was saved): what is pending for it in `view` is for `to`, its row too.
    pub fn rename(&mut self, view: View, account: &str, from: &str, to: &str) {
        let view = view.base();
        self.forget(view, account, to);
        if let Some(mut entry) = self
            .entries
            .remove(&(view, account.to_string(), from.to_string()))
        {
            if let Some(mail) = &mut entry.mail {
                mail.id = Some(to.to_string());
            }
            self.entries
                .insert((view, account.to_string(), to.to_string()), entry);
        }
    }

    pub fn forget(&mut self, view: View, account: &str, thread: &str) {
        self.entries
            .remove(&(view.base(), account.to_string(), thread.to_string()));
    }

    /// Applies the changes to `mails`, the listing of `view` with `shown` the account on
    /// screen (`account_of` says each row's). `listed`: freshly listed by the server, so a
    /// change it already shows is no longer kept. `remove`: threads that left are taken
    /// out, but for those `keep` holds: the list on screen keeps its own (they stay in it,
    /// cleared, for Undo). Every account's mailboxes take only the changes of the accounts
    /// `in_space` holds for (the Space shown's): another Space's never show in them.
    #[allow(clippy::too_many_arguments)]
    pub fn apply(
        &mut self,
        view: View,
        shown: &str,
        mails: &mut Vec<Mail>,
        listed: bool,
        keep: impl Fn(&Mail) -> bool,
        account_of: impl Fn(&Mail) -> String,
        in_space: impl Fn(&str) -> bool,
    ) {
        self.entries.retain(|_, e| e.at.elapsed() < KEPT);
        if self.entries.is_empty() {
            return;
        }
        let every = matches!(view, View::Every(_));
        let base = view.base();
        let mut ours: Vec<(&Key, &Entry)> = self
            .entries
            .iter()
            .filter(|((v, account, _), _)| {
                *v == base
                    && if every {
                        in_space(account)
                    } else {
                        account == shown
                    }
            })
            .collect();
        if ours.is_empty() {
            return;
        }
        ours.sort_by_key(|(_, e)| e.order);
        // Each row's thread and account, looked up once rather than once per change.
        let whose: Vec<Option<(String, String)>> = mails
            .iter()
            .map(|m| m.id.clone().map(|id| (id, account_of(m))))
            .collect();
        let there: HashSet<(&str, &str)> = whose
            .iter()
            .flatten()
            .map(|(id, account)| (id.as_str(), account.as_str()))
            .collect();
        let mut agreed = Vec::new();
        let mut leaving: HashSet<(String, String)> = HashSet::new();
        let mut coming = Vec::new();
        for (key, entry) in ours {
            let (_, account, thread) = key;
            let listed_there = there.contains(&(thread.as_str(), account.as_str()));
            match (&entry.mail, listed_there) {
                (Some(_), true) | (None, false) => {
                    if listed {
                        agreed.push(key.clone());
                    }
                }
                (Some(mail), false) => {
                    let mut mail = mail.clone();
                    // A row names its account when it is not the one on screen.
                    mail.account = (every || account != shown).then(|| account.clone());
                    coming.push(mail);
                }
                (None, true) => {
                    leaving.insert((thread.clone(), account.clone()));
                }
            }
        }
        // The first row of each thread that left goes, unless `keep` holds for it.
        if !leaving.is_empty() {
            let mut gone = whose
                .iter()
                .map(|row| row.as_ref().is_some_and(|row| leaving.remove(row)));
            let mut keeping = Vec::with_capacity(mails.len());
            for mail in mails.drain(..) {
                if gone.next() != Some(true) || keep(&mail) {
                    keeping.push(mail);
                }
            }
            *mails = keeping;
        }
        // Each in by its date, in one pass: before the first row older than it, after
        // those as old, and after the ones put in before it (the list is newest first).
        if !coming.is_empty() {
            coming.sort_by_key(|m| std::cmp::Reverse(m.timestamp_ms));
            let mut coming = coming.into_iter().peekable();
            let mut merged = Vec::with_capacity(mails.len() + coming.len());
            for mail in mails.drain(..) {
                while let Some(newer) = coming.next_if(|c| mail.timestamp_ms < c.timestamp_ms) {
                    merged.push(newer);
                }
                merged.push(mail);
            }
            merged.extend(coming);
            *mails = merged;
        }
        for key in agreed {
            self.entries.remove(&key);
        }
    }

    /// Forgets the changes to label mailboxes, which are known by their place in one
    /// account's labels.
    pub fn forget_labels(&mut self) {
        self.entries
            .retain(|(v, _, _), _| !matches!(v, View::Label(_)));
    }

    #[cfg(test)]
    pub fn clear(&mut self) {
        self.entries.clear();
    }
}

/// The lists kept in memory for a return, by mailbox (`Nimbra::cache`).
pub type Kept = std::collections::HashMap<View, Vec<Mail>>;

/// Takes a thread (of `account`) out of every list kept for a return of the mailboxes it
/// left (`left`, by their `base`): one account's (the one shown's, as its rows name no
/// account) and every account's. Not `skip`, the list on screen, which keeps its own for
/// Undo. Returns what it took, and from where, for `put_back`.
pub fn prune(
    kept: &mut Kept,
    left: &[View],
    skip: View,
    shown: &str,
    account: &str,
    thread: &str,
) -> Vec<(View, Mail)> {
    let mut taken = Vec::new();
    for (view, list) in kept.iter_mut() {
        if *view == skip || !left.contains(&view.base()) {
            continue;
        }
        if !view.is_every() && account != shown {
            continue;
        }
        let whose = |m: &Mail| m.account.clone().unwrap_or_else(|| shown.to_string());
        while let Some(at) = list
            .iter()
            .position(|m| m.id.as_deref() == Some(thread) && whose(m) == account)
        {
            taken.push((*view, list.remove(at)));
        }
    }
    taken
}

/// Puts back what `prune` took, at its date, in the lists still kept that do not have it.
pub fn put_back(kept: &mut Kept, taken: Vec<(View, Mail)>) {
    for (view, mail) in taken {
        let Some(list) = kept.get_mut(&view) else {
            continue;
        };
        if list
            .iter()
            .any(|m| m.id == mail.id && m.account == mail.account)
        {
            continue;
        }
        let at = list
            .iter()
            .position(|m| m.timestamp_ms < mail.timestamp_ms)
            .unwrap_or(list.len());
        list.insert(at, mail);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mail(id: &str, at: i64) -> Mail {
        Mail {
            row: crate::data::Row {
                id: Some(id.into()),
                timestamp_ms: at,
                ..Default::default()
            },
            ..Default::default()
        }
    }

    fn ids(mails: &[Mail]) -> Vec<&str> {
        mails.iter().filter_map(|m| m.id.as_deref()).collect()
    }

    #[test]
    fn every_accounts_mailbox_takes_only_the_changes_of_the_space_shown() {
        let mut pending = Pending::default();
        pending.add(View::Inbox, "a", &mail("t1", 10));
        pending.add(View::Inbox, "other", &mail("t2", 20));
        let whose = |m: &Mail| m.account.clone().unwrap_or_else(|| "a".into());
        let mut every = Vec::new();
        pending.apply(
            View::ALL_INBOXES,
            "a",
            &mut every,
            false,
            |_| false,
            whose,
            |account| account == "a",
        );
        assert_eq!(ids(&every), ["t1"]);
        // Kept for its own Space's, until a listing there agrees.
        let mut theirs = Vec::new();
        pending.apply(
            View::ALL_INBOXES,
            "other",
            &mut theirs,
            false,
            |_| false,
            whose,
            |account| account == "other",
        );
        assert_eq!(ids(&theirs), ["t2"]);
    }

    #[test]
    fn a_draft_moved_to_another_thread_is_pending_under_that_one() {
        let mut pending = Pending::default();
        pending.add(View::Drafts, "a", &mail("t1", 10));
        pending.add(View::Drafts, "b", &mail("t1", 10));
        pending.rename(View::Drafts, "a", "t1", "t2");
        pending.remove(View::Drafts, "a", "t1");
        // A list from before the save has it under its old thread: that one goes, the new
        // one shows; another account's same id is left alone.
        let mut theirs = mail("t1", 10);
        theirs.account = Some("b".into());
        let mut list = vec![mail("t1", 10), theirs];
        let whose = |m: &Mail| m.account.clone().unwrap_or_else(|| "a".into());
        pending.apply(
            View::every(View::Drafts),
            "a",
            &mut list,
            false,
            |_| false,
            whose,
            |_| true,
        );
        assert_eq!(ids(&list), ["t1", "t2"]);
        assert_eq!(list[0].account.as_deref(), Some("b"));
        assert_eq!(list[1].account.as_deref(), Some("a"));
        // Once a listing agrees, nothing is kept for it.
        let mut listed = vec![mail("t2", 10)];
        pending.apply(
            View::Drafts,
            "a",
            &mut listed,
            true,
            |_| false,
            whose,
            |_| true,
        );
        pending.apply(
            View::Drafts,
            "a",
            &mut listed,
            true,
            |_| false,
            whose,
            |_| true,
        );
        assert_eq!(ids(&listed), ["t2"]);
        assert!(pending.entries.keys().all(|(_, account, _)| account == "b"));
    }

    #[test]
    fn a_thread_trashed_leaves_every_kept_list_at_once_and_undo_puts_it_back() {
        let every = View::every(View::Drafts);
        let mut kept = Kept::new();
        kept.insert(View::Drafts, vec![mail("d2", 20), mail("d1", 10)]);
        let mut theirs = mail("d1", 10);
        theirs.account = Some("b".into());
        let mut mine = mail("d1", 10);
        mine.account = Some("a".into());
        kept.insert(every, vec![mail_of("d2", 20, "a"), mine, theirs]);
        kept.insert(View::Sent, vec![mail("d1", 10)]);
        let taken = prune(&mut kept, &[View::Drafts], View::Inbox, "a", "a", "d1");
        // Out of the account's Drafts and every account's, not another account's same id,
        // and not out of a mailbox it did not leave.
        assert_eq!(taken.len(), 2);
        assert_eq!(ids(&kept[&View::Drafts]), ["d2"]);
        assert_eq!(ids(&kept[&every]), ["d2", "d1"]);
        assert_eq!(kept[&every][1].account.as_deref(), Some("b"));
        assert_eq!(ids(&kept[&View::Sent]), ["d1"]);
        // The list on screen is left as it is.
        let on_screen = prune(&mut kept, &[View::Sent], View::Sent, "a", "a", "d1");
        assert!(on_screen.is_empty());
        put_back(&mut kept, taken);
        assert_eq!(ids(&kept[&View::Drafts]), ["d2", "d1"]);
        assert_eq!(ids(&kept[&every]), ["d2", "d1", "d1"]);
    }

    fn mail_of(id: &str, at: i64, account: &str) -> Mail {
        let mut m = mail(id, at);
        m.account = Some(account.into());
        m
    }

    #[test]
    fn a_change_shows_in_its_mailbox_until_the_listing_agrees() {
        let mut pending = Pending::default();
        pending.add(View::Starred, "a", &mail("t2", 20));
        pending.remove(View::Starred, "a", "t9");
        let account = |_: &Mail| "a".to_string();
        // A stale listing: the starred one goes in by its date, the other comes out.
        let mut shown = vec![mail("t9", 90), mail("t3", 30), mail("t1", 10)];
        pending.apply(
            View::Starred,
            "a",
            &mut shown,
            false,
            |_| false,
            account,
            |_| true,
        );
        assert_eq!(ids(&shown), ["t3", "t2", "t1"]);
        // Another mailbox, and another account's Starred, are left alone.
        let mut inbox = vec![mail("t9", 90)];
        pending.apply(
            View::Inbox,
            "a",
            &mut inbox,
            false,
            |_| false,
            account,
            |_| true,
        );
        assert_eq!(ids(&inbox), ["t9"]);
        let mut other = vec![mail("t9", 90)];
        pending.apply(
            View::Starred,
            "b",
            &mut other,
            false,
            |_| false,
            |_| "b".to_string(),
            |_| true,
        );
        assert_eq!(ids(&other), ["t9"]);
        // A fresh listing that shows both: nothing is kept any more.
        let mut listed = vec![mail("t2", 20)];
        pending.apply(
            View::Starred,
            "a",
            &mut listed,
            true,
            |_| false,
            account,
            |_| true,
        );
        assert!(pending.entries.is_empty());
        // The list on screen keeps its own leavers: a removal is only agreed with there.
        pending.remove(View::Inbox, "a", "t5");
        let mut on_screen = vec![mail("t5", 50)];
        pending.apply(
            View::Inbox,
            "a",
            &mut on_screen,
            true,
            |_| true,
            account,
            |_| true,
        );
        assert_eq!(ids(&on_screen), ["t5"]);
        // A thread that left elsewhere (trashed from one account's Drafts) is not in a
        // stale listing of every account's Drafts, nor in that account's own.
        pending.remove(View::Drafts, "a", "d1");
        pending.remove(View::Drafts, "a", "d2");
        let mut every = vec![mail("d2", 20), mail("d1", 10), mail("d3", 5)];
        every[2].account = Some("b".into());
        let whose = |m: &Mail| m.account.clone().unwrap_or_else(|| "a".to_string());
        pending.apply(
            View::every(View::Drafts),
            "a",
            &mut every,
            true,
            |_| false,
            whose,
            |_| true,
        );
        assert_eq!(ids(&every), ["d3"]);
        let mut own = vec![mail("d2", 20), mail("d1", 10)];
        pending.apply(
            View::Drafts,
            "a",
            &mut own,
            false,
            |_| false,
            account,
            |_| true,
        );
        assert!(own.is_empty());
        // Undone: forgotten, so they show again.
        pending.forget(View::Drafts, "a", "d1");
        pending.forget(View::Drafts, "a", "d2");
        let mut back = vec![mail("d2", 20), mail("d1", 10)];
        pending.apply(
            View::Drafts,
            "a",
            &mut back,
            false,
            |_| false,
            account,
            |_| true,
        );
        assert_eq!(ids(&back), ["d2", "d1"]);
        pending.clear();
        // Starred again after being unstarred: only the last change counts.
        pending.remove(View::Starred, "a", "t2");
        pending.add(View::Starred, "a", &mail("t2", 20));
        assert_eq!(pending.entries.len(), 1);
    }

    #[test]
    fn threads_coming_in_go_by_their_date_after_those_as_old() {
        let mut pending = Pending::default();
        pending.add(View::Trash, "a", &mail("n2", 20));
        pending.add(View::Trash, "a", &mail("n9", 90));
        pending.add(View::Trash, "a", &mail("n1", 5));
        pending.add(View::Trash, "a", &mail("m2", 20));
        let mut trash = vec![mail("t5", 50), mail("t2", 20), mail("t1", 10)];
        pending.apply(
            View::Trash,
            "a",
            &mut trash,
            false,
            |_| false,
            |_| "a".into(),
            |_| true,
        );
        assert_eq!(ids(&trash), ["n9", "t5", "t2", "n2", "m2", "t1", "n1"]);
    }
}

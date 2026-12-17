//! Labels and folders dragged among the sidebar's: onto the middle of another, one goes
//! inside it (a rename on the server, with Undo); onto the edge of one beside it, it takes
//! a place above or below (the sidebar's order, kept here); onto their section's title, it
//! goes back to the top. Where it would go shows as it is dragged (`Nimbra::drop_mark`).

use super::*;
use gpui::{Bounds, Pixels, px};
use std::cell::Cell;
use std::rc::Rc;

/// How much of a row, at its top and at its bottom, puts what is dropped there beside it.
const EDGE: f32 = 0.25;

/// Where a label dropped on another's row goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Place {
    Above,
    Below,
    Inside,
}

/// Where one label can go on another's row.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Onto {
    /// Above and below it: they are side by side, whose order the sidebar keeps.
    beside: bool,
    /// Inside it.
    inside: bool,
    /// The labels inside it show under it, where "below" would look like inside.
    open: bool,
}

impl Onto {
    /// Where a label let go at `y` on the row at `row` goes, if anywhere.
    fn place(self, y: Pixels, row: Bounds<Pixels>) -> Option<Place> {
        let height = f32::from(row.size.height);
        if height <= 0. {
            return None;
        }
        let at = f32::from(y - row.top()) / height;
        if !(0. ..=1.).contains(&at) {
            return None;
        }
        let edge = if self.inside { EDGE } else { 0.5 };
        if self.beside && at < edge {
            Some(Place::Above)
        } else if self.beside && !self.open && at >= 1. - edge {
            Some(Place::Below)
        } else {
            self.inside.then_some(Place::Inside)
        }
    }
}

/// What Undo takes back after a label was dropped in another (`Nimbra::undo_nested`): its
/// name now, the one it had, and the accounts it was renamed in.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Nested {
    pub(super) accounts: Vec<String>,
    pub(super) now: String,
    pub(super) was: String,
}

/// The whole name `old` gets inside `parent` (at the top with none), keeping its own name.
/// None where it cannot go: it is there already, in itself, where another has that name,
/// or where Proton Mail Bridge (`proton`) does not take it.
fn name_inside(names: &[&str], old: &str, parent: Option<&str>, proton: bool) -> Option<String> {
    let own = old.rsplit('/').next().filter(|own| !own.is_empty())?;
    if let Some(parent) = parent {
        let itself = labels::renamed_path(parent, old, "").is_some();
        if itself || (proton && !labels::bridge_nest_ok(parent, Some(old))) {
            return None;
        }
    }
    let new = match parent {
        Some(parent) => format!("{parent}/{own}"),
        // The top, on Proton Mail Bridge, is its Folders or its Labels.
        None if proton => format!("{}/{own}", labels::in_proton(old)?.0.holder()),
        None => own.to_string(),
    };
    let taken = names.iter().any(|name| name.eq_ignore_ascii_case(&new));
    (!taken).then_some(new)
}

impl Nimbra {
    /// The whole name of the label `view`: the shown account's, or every account's by it.
    fn label_name_of(&self, view: View) -> Option<&str> {
        let View::Label(index) = view.base() else {
            return None;
        };
        if view.is_every() {
            self.every_labels.get(index).map(|l| l.name.as_str())
        } else {
            self.labels.get(index).map(|l| l.name.as_str())
        }
    }

    /// The names of the labels beside `view`'s: every account's, or the shown one's own.
    fn names_beside(&self, view: View) -> Vec<&str> {
        if view.is_every() {
            self.every_labels.iter().map(|l| l.name.as_str()).collect()
        } else {
            let own = self.labels.iter().filter(|l| l.shared.is_none());
            own.map(|l| l.name.as_str()).collect()
        }
    }

    /// The name the label `dragged` gets inside `parent`, or at the top (`name_inside`).
    fn nested_name(&self, dragged: View, parent: Option<View>) -> Option<String> {
        let old = self.label_name_of(dragged)?;
        let parent = match parent {
            Some(parent) => Some(self.label_name_of(parent)?),
            None => None,
        };
        let proton = !dragged.is_every() && keyboard::on_bridge(&self.labels);
        name_inside(&self.names_beside(dragged), old, parent, proton)
    }

    /// Where the label `dragged` can go on the row of `onto`, whose labels show when `open`.
    fn label_onto(&self, dragged: View, onto: View, open: bool) -> Onto {
        let (Some(from), Some(to)) = (self.label_name_of(dragged), self.label_name_of(onto)) else {
            return Onto::default();
        };
        if dragged == onto {
            return Onto::default();
        }
        let names = self.names_beside(dragged);
        Onto {
            beside: labels::parent_of(from, &names).0 == labels::parent_of(to, &names).0,
            inside: self.nested_name(dragged, Some(onto)).is_some(),
            open,
        }
    }

    /// Laid over the row of `onto`, kept in `at`: while a label is held over it, what would
    /// become of it there. A line above or below, or the row lit to go inside.
    pub(super) fn drop_mark(
        &self,
        t: &Theme,
        onto: View,
        open: bool,
        at: Rc<Cell<Bounds<Pixels>>>,
        cx: &App,
    ) -> impl IntoElement + use<> {
        let can = self
            .dragged_label
            .filter(|_| cx.has_active_drag())
            .map(|dragged| self.label_onto(dragged, onto, open));
        let (line, lit) = (t.violet, t.violet.opacity(0.14));
        gpui::canvas(
            move |bounds, _, _| at.set(bounds),
            move |bounds, _, window, _| {
                let pointer = window.mouse_position();
                // Not over a row scrolled out of sight.
                let seen = bounds.intersect(&window.content_mask().bounds);
                let Some(place) = can
                    .filter(|_| seen.contains(&pointer))
                    .and_then(|can| can.place(pointer.y, bounds))
                else {
                    return;
                };
                let zoom = crate::ui::zoom();
                let thick = px(2. * zoom);
                let edge = |y: Pixels| {
                    let left = gpui::point(bounds.left(), y - thick / 2.);
                    gpui::fill(
                        Bounds::new(left, gpui::size(bounds.size.width, thick)),
                        line,
                    )
                };
                window.paint_quad(match place {
                    Place::Above => edge(bounds.top() + thick / 2.),
                    Place::Below => edge(bounds.bottom() - thick / 2.),
                    Place::Inside => {
                        gpui::fill(bounds, lit).corner_radii(px(sidebar::NAV_RADIUS * zoom))
                    }
                });
            },
        )
        .absolute()
        .inset_0()
    }

    /// The label `dragged` let go at `y` on the row of `onto`, at `row`: whether it goes
    /// anywhere from there.
    pub(super) fn drop_label(
        &mut self,
        dragged: View,
        onto: View,
        open: bool,
        (y, row): (Pixels, Bounds<Pixels>),
        cx: &mut Context<Self>,
    ) -> bool {
        match self.label_onto(dragged, onto, open).place(y, row) {
            Some(Place::Inside) => self.nest_label(dragged, Some(onto), cx),
            Some(place) => {
                self.place_label(dragged, onto, place == Place::Below, cx);
                true
            }
            None => false,
        }
    }

    /// Puts the label `dragged` inside `parent`, or back at the top, on the server: it and
    /// the labels inside it are renamed, as the label sheet's "Nest under" does, and Undo
    /// takes it back. False where it cannot go.
    pub(super) fn nest_label(
        &mut self,
        dragged: View,
        parent: Option<View>,
        cx: &mut Context<Self>,
    ) -> bool {
        let (Some(name), Some(old)) = (
            self.nested_name(dragged, parent),
            self.label_name_of(dragged).map(str::to_string),
        ) else {
            return false;
        };
        let View::Label(index) = dragged.base() else {
            return false;
        };
        let labels = if dragged.is_every() {
            self.every_labels[index].ids.clone()
        } else {
            vec![(self.account_id.clone(), self.labels[index].id.clone())]
        };
        self.edit_label(labels, old, name, None, true, cx);
        true
    }

    /// Whether the label being dragged can go to the top, from its section's title.
    pub(super) fn can_unnest(&self, dragged: View) -> bool {
        self.nested_name(dragged, None).is_some()
    }

    /// Undo for a label dropped in another: back where it was, in each account it moved in.
    pub(super) fn undo_nest(&mut self, nested: Nested, cx: &mut Context<Self>) {
        // By name: an IMAP folder's id is its name, and changed with it.
        let labels = nested
            .accounts
            .iter()
            .filter_map(|account| {
                let label = self
                    .labels_of(account)
                    .iter()
                    .find(|l| l.name == nested.now)?;
                Some((account.clone(), label.id.clone()))
            })
            .collect();
        self.edit_label(labels, nested.now, nested.was, None, false, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAMES: [&str; 6] = [
        "Clients",
        "Clients/Acme",
        "Tech",
        "Tech/Charts",
        "Charts",
        "[Gmail]/Trash/Old",
    ];

    fn inside(old: &str, parent: Option<&str>) -> Option<String> {
        name_inside(&NAMES, old, parent, false)
    }

    #[test]
    fn a_label_keeps_its_own_name_where_it_goes() {
        assert_eq!(
            inside("Clients", Some("Tech")).as_deref(),
            Some("Tech/Clients")
        );
        assert_eq!(
            inside("Clients/Acme", Some("Tech")).as_deref(),
            Some("Tech/Acme")
        );
        assert_eq!(inside("Clients/Acme", None).as_deref(), Some("Acme"));
        // One whose parents are not listed leaves them behind.
        assert_eq!(
            inside("[Gmail]/Trash/Old", Some("Tech")).as_deref(),
            Some("Tech/Old")
        );
    }

    #[test]
    fn a_label_does_not_go_where_it_cannot() {
        // In itself, or a label inside it.
        assert_eq!(inside("Clients", Some("Clients")), None);
        assert_eq!(inside("Clients", Some("Clients/Acme")), None);
        // Where it is already.
        assert_eq!(inside("Clients/Acme", Some("Clients")), None);
        assert_eq!(inside("Clients", None), None);
        // Where another has its name.
        assert_eq!(inside("Charts", Some("Tech")), None);
        assert_eq!(inside("Tech/Charts", None), None);
    }

    #[test]
    fn on_proton_a_folder_stays_a_folder() {
        let names = ["Folders/A", "Folders/A/B", "Folders/C", "Labels/Todo"];
        let inside = |old, parent| name_inside(&names, old, parent, true);
        assert_eq!(
            inside("Folders/C", Some("Folders/A")).as_deref(),
            Some("Folders/A/C")
        );
        assert_eq!(inside("Folders/A/B", None).as_deref(), Some("Folders/B"));
        assert_eq!(inside("Folders/C", Some("Labels/Todo")), None);
        assert_eq!(inside("Labels/Todo", Some("Folders/A")), None);
        assert_eq!(inside("Labels/Todo", None), None);
    }

    #[test]
    fn the_middle_of_a_row_is_inside_and_its_edges_beside() {
        let row = Bounds::new(gpui::point(px(0.), px(100.)), gpui::size(px(200.), px(40.)));
        let can = |beside, inside, open| Onto {
            beside,
            inside,
            open,
        };
        let at = |can: Onto, y: f32| can.place(px(y), row);
        let both = can(true, true, false);
        assert_eq!(at(both, 104.), Some(Place::Above));
        assert_eq!(at(both, 120.), Some(Place::Inside));
        assert_eq!(at(both, 136.), Some(Place::Below));
        assert_eq!(at(both, 141.), None);
        // Not beside it: the whole row is inside.
        assert_eq!(at(can(false, true, false), 104.), Some(Place::Inside));
        // Not inside: above or below, whichever is nearer.
        assert_eq!(at(can(true, false, false), 115.), Some(Place::Above));
        assert_eq!(at(can(true, false, false), 125.), Some(Place::Below));
        // Its labels show under it: its lower edge is inside too.
        assert_eq!(at(can(true, true, true), 136.), Some(Place::Inside));
        assert_eq!(at(Onto::default(), 120.), None);
    }
}

//! The main window's panes (the sidebar, the list and the reading pane), each a view of its
//! own so that scrolling one draws only that one.
//!
//! GPUI draws a view again when it is notified, and a scroll (a hover, an element's own
//! animation) notifies the view it happened in. With the whole window one view, every step
//! of a scroll built and laid out the sidebar, the list and the conversation. Here each pane
//! is cached (`Entity::cached`): it keeps last frame's drawing until it is notified, or its
//! place, clip or text style changes.
//!
//! `Nimbra` keeps all the state, and each pane draws with its methods, so their listeners
//! are bound to it as before. A pane watches it: any change to `Nimbra` (its `cx.notify()`,
//! a frame it asks for) draws every pane again, as it did when they were one view.

use super::Nimbra;
use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render,
    StyleRefinement, Styled as _, Subscription, WeakEntity, Window, div,
};

/// How a pane is drawn: one of `Nimbra`'s, with its context.
type Draw = fn(&mut Nimbra, &mut Window, &mut Context<Nimbra>) -> AnyElement;

/// One pane: drawn by `Nimbra`, and again whenever `Nimbra` changes.
pub(super) struct PaneView {
    nimbra: WeakEntity<Nimbra>,
    draw: Draw,
    _watch: Subscription,
}

impl PaneView {
    fn new(nimbra: &Entity<Nimbra>, draw: Draw, cx: &mut App) -> Entity<Self> {
        cx.new(|cx| Self {
            nimbra: nimbra.downgrade(),
            draw,
            _watch: cx.observe(nimbra, |_, _, cx| cx.notify()),
        })
    }
}

impl Render for PaneView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let draw = self.draw;
        // With the main window's desk in use, as the window's own render has it: the pane
        // is drawn after that render has given it back (`desk.rs`), and another window
        // with the keyboard would lend this one its composer.
        let content = self
            .nimbra
            .update(cx, |nimbra, cx| {
                nimbra.on_desk(None, cx, |nimbra, cx| draw(nimbra, window, cx))
            })
            .ok();
        // As the room it is given (a cached view is laid out by its style, not its content),
        // and a row, as the panes were in the window's.
        div().size_full().flex().children(content)
    }
}

/// The three panes, made with the window's first frame.
#[derive(Clone)]
pub(super) struct Panes {
    pub sidebar: Entity<PaneView>,
    pub list: Entity<PaneView>,
    pub reader: Entity<PaneView>,
}

impl Panes {
    pub fn new(cx: &mut Context<Nimbra>) -> Self {
        let nimbra = cx.entity();
        Self {
            sidebar: PaneView::new(&nimbra, sidebar, cx),
            list: PaneView::new(&nimbra, list, cx),
            reader: PaneView::new(&nimbra, reader, cx),
        }
    }
}

/// A pane, filling the element it is put in. That element gives it its place.
pub(super) fn embed(pane: &Entity<PaneView>) -> impl IntoElement {
    pane.clone().cached(StyleRefinement::default().size_full())
}

fn sidebar(nimbra: &mut Nimbra, window: &mut Window, cx: &mut Context<Nimbra>) -> AnyElement {
    nimbra.scroll_sidebar_at_edge(window, cx);
    let t = nimbra.theme();
    let floating = nimbra.sidebar_floats();
    nimbra.sidebar(&t, floating, cx).into_any_element()
}

fn list(nimbra: &mut Nimbra, window: &mut Window, cx: &mut Context<Nimbra>) -> AnyElement {
    let t = nimbra.theme();
    nimbra.list(&t, window, cx).into_any_element()
}

/// Beside the list: what is picked, the open conversation, or the pane waiting for one.
fn reader(nimbra: &mut Nimbra, _: &mut Window, cx: &mut Context<Nimbra>) -> AnyElement {
    let t = nimbra.theme();
    if nimbra.picked.len() >= 2 {
        nimbra.bulk_pane(&t, cx).into_any_element()
    } else if nimbra.reader_waits() {
        nimbra.idle_pane(&t).into_any_element()
    } else {
        nimbra.reading(&t, cx).into_any_element()
    }
}

impl Nimbra {
    /// Only the reading pane changed (where it is scrolled to): it alone is drawn again.
    /// Before the first frame there are no panes, and the window is.
    pub(super) fn notify_reader(&self, cx: &mut Context<Self>) {
        match &self.panes {
            Some(panes) => panes.reader.update(cx, |_, cx| cx.notify()),
            None => cx.notify(),
        }
    }

    /// The next frame for the reading pane alone, asked while the window draws. Asked as
    /// the window's (`Window::request_animation_frame`), every pane would be drawn again.
    pub(super) fn reader_frame(&self, window: &mut Window) {
        let Some(reader) = self.panes.as_ref().map(|panes| panes.reader.downgrade()) else {
            return window.request_animation_frame();
        };
        window.on_next_frame(move |_, cx| {
            reader.update(cx, |_, cx| cx.notify()).ok();
        });
    }

    /// Only the sidebar changed (where it is scrolled to): it alone is drawn again.
    pub(super) fn notify_sidebar(&self, cx: &mut Context<Self>) {
        match &self.panes {
            Some(panes) => panes.sidebar.update(cx, |_, cx| cx.notify()),
            None => cx.notify(),
        }
    }

    /// The next frame for the sidebar alone, as `reader_frame` is for the reading pane.
    pub(super) fn sidebar_frame(&self, window: &mut Window) {
        let Some(sidebar) = self.panes.as_ref().map(|panes| panes.sidebar.downgrade()) else {
            return window.request_animation_frame();
        };
        window.on_next_frame(move |_, cx| {
            sidebar.update(cx, |_, cx| cx.notify()).ok();
        });
    }
}

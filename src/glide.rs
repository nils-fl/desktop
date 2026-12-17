//! How a dragged card moves: it follows the pointer on a spring (it trails a fast move and
//! settles under the pointer), pops up a little as it is picked up, shrinks over a place it
//! can be dropped in (`zone`, the sidebar for conversations) so the place shows past it,
//! and once let go either shrinks into where it was dropped or flies back to where it came
//! from. With Reduce motion on, it stays under the pointer and simply goes.
//!
//! A drag starts with `start` (in an `on_drag` constructor): the view it returns draws the
//! card each frame. The window's root has a `layer`, which hears the button come up and
//! draws the cards on their way over everything, and a drop listener calls `landed`, so the
//! card knows which way to go.
//!
//! A list that reorders by dragging wraps each row in a `slot`: while a row of it is
//! dragged (`start_in`), the rows between where it was and where the pointer is slide aside
//! to open a gap where it would go, and slide back if it is let go elsewhere. Only a row's
//! contents slide; the row itself, which takes the drop, stays in its place, so the row a
//! drop lands on is the one whose place the gap shows.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui::{
    AnyElement, App, AppContext as _, Bounds, Context, Entity, InteractiveElement as _,
    IntoElement, ParentElement as _, Pixels, Point, Render, Stateful, Styled as _, Window,
    WindowId, deferred, div, point, prelude::FluentBuilder as _, px,
};

/// What a dragged value draws as it follows the pointer.
pub trait Card: Clone + 'static {
    /// The card in `pose`, picked up `grab` into what was dragged, whose size was `size`
    /// (known for a row measured with `measure` or in a `slot`).
    fn card(&self, pose: Pose, grab: Point<Pixels>, size: Option<gpui::Size<Pixels>>)
    -> AnyElement;

    /// Whether it grows and shrinks (it pops up as it is lifted, and shrinks over a drop
    /// zone): a row lifted as it is (`lifted`) keeps its size, so it lands back in its shape.
    fn scales(&self) -> bool {
        true
    }

    /// Whether it turns into another shape over a drop zone (`Pose::morph`): a row of the
    /// list becoming a small card that fits the sidebar's rows, and back.
    fn morphs(&self) -> bool {
        false
    }

    /// Where in the card the pointer holds it, picked up `grab` into what was dragged and
    /// `morph` of the way to its other shape: by default the same place, so the card lifts
    /// off exactly where it was.
    fn anchor(&self, grab: Point<Pixels>, morph: f32) -> Point<Pixels> {
        let _ = morph;
        grab
    }
}

/// How a card shows at a moment of its drag.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    /// Its size, 1 being its own.
    pub scale: f32,
    /// How raised: 1 as it is dragged, down to 0 as a row's card settles back into the
    /// row (`lifted`), its background, ring and shadow going as it does.
    pub lift: f32,
    /// How far it has turned into its other shape (`Card::morphs`): 0 not at all, 1 all.
    pub morph: f32,
}

/// Draws a row's look in its card's shape (`Card::morphs`) as a value `from` its row's to
/// `to` its small card's: halfway at `morph` 0.5.
pub fn blend(from: f32, to: f32, morph: f32) -> f32 {
    from + (to - from) * morph
}

/// The size `measure` (or a `slot`) last saw `key` of `list` drawn at.
pub fn size_of(list: &'static str, key: u64) -> Option<gpui::Size<Pixels>> {
    SIZES.with(|sizes| sizes.borrow().get(&(list, key)).copied())
}

/// A row's place being kept, so its card knows its size (`Card::card`): drawn over the row,
/// as `slot` rows have it.
pub fn measure(list: &'static str, key: u64) -> impl IntoElement {
    gpui::canvas(
        move |bounds, _, _| {
            SIZES.with(|sizes| sizes.borrow_mut().insert((list, key), bounds.size));
        },
        |_, _, _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// How a row looks, drawn again for its card (`lifted`).
pub type Look = Rc<dyn Fn() -> AnyElement>;

/// A list's row lifted off it as a card: drawn as it is (`look`), at its own size, on a
/// raised background with the cards' ring and shadow, rounded `radius`; `lift` (0 to 1)
/// says how much of them shows, so a card settling into its place becomes the row.
pub fn lifted(
    look: AnyElement,
    size: Option<gpui::Size<Pixels>>,
    radius: f32,
    lift: f32,
    t: &crate::theme::Theme,
) -> AnyElement {
    use crate::ui::{dp, shadow};
    div()
        .relative()
        .flex()
        .flex_col()
        .justify_center()
        .when_some(size, |d, size| d.w(size.width).h(size.height))
        .rounded(dp(radius))
        .bg(t.raised.opacity(lift))
        .shadow(vec![shadow(
            t.shadow.opacity(lift),
            10. * lift,
            28. * lift,
            -6. * lift,
        )])
        .cursor(gpui::CursorStyle::ClosedHand)
        .child(look)
        // The ring over it, so the row's own look stays where it was.
        .child(
            div()
                .absolute()
                .inset_0()
                .rounded(dp(radius))
                .border_1()
                .border_color(t.border_strong.opacity(lift)),
        )
        .into_any_element()
}

/// The card's size over a drop zone: small enough to see the place under it.
const ZONE_SCALE: f32 = 0.72;
/// The spring a card turns into its other shape on (`Card::morphs`), and back.
const MORPH_STIFFNESS: f32 = 420.;
const MORPH_DAMPING: f32 = 0.9;
/// The size it pops up from as it is picked up (a spring brings it to 1, a little past).
const LIFT_FROM: f32 = 0.94;
/// The springs: how stiff, and how damped (1 is just not bouncing; less swings past).
const SCALE_STIFFNESS: f32 = 700.;
const SCALE_DAMPING: f32 = 0.6;
/// How long a card takes to shrink into a drop, and to fly back once dropped nowhere.
const LAND: Duration = Duration::from_millis(200);
const RETURN: Duration = Duration::from_millis(320);
/// A row's card settling into its place: the spring it moves there on (soft, hardly
/// bouncing), how long its lift takes to go, and the longest it may take in all.
const SETTLE_STIFFNESS: f32 = 380.;
const SETTLE_DAMPING: f32 = 0.86;
const MORPH: Duration = Duration::from_millis(300);
const SETTLE_MAX: Duration = Duration::from_millis(900);
/// The longest step a spring takes at once: a slow frame doesn't make it jump.
const MAX_STEP: f32 = 1. / 120.;
/// The spring rows slide aside on: quick, and only just bouncing.
const SLIDE_STIFFNESS: f32 = 600.;
const SLIDE_DAMPING: f32 = 0.86;

/// The view an `on_drag` returns: the dragged value and its motion.
pub struct Dragging<C: Card> {
    card: C,
    grab: Point<Pixels>,
    motion: Option<Motion>,
    /// The list it was dragged from, and its row's key there (`slot`).
    row: Option<(&'static str, u64)>,
    /// The row's size, for a card drawn as the row (`lifted`).
    size: Option<gpui::Size<Pixels>>,
}

/// Starts a drag of `card` picked up `grab` into its element: a closed hand until it is
/// let go, and the card that follows the pointer.
pub fn start<C: Card>(
    card: &C,
    grab: Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<Dragging<C>> {
    // The drag starts once the `on_drag` constructor returns.
    window.defer(cx, |window, cx| {
        cx.set_active_drag_cursor_style(gpui::CursorStyle::ClosedHand, window);
    });
    LIVE.with(|live| *live.borrow_mut() = None);
    cx.new(|_| Dragging {
        card: card.clone(),
        grab,
        motion: None,
        row: None,
        size: None,
    })
}

/// As `start`, for the row `key` of `list`, a list that reorders by dragging (`slot`): its
/// card knows the row's size, and with `slides` the other rows make room as it moves.
pub fn start_in<C: Card>(
    list: &'static str,
    key: u64,
    slides: bool,
    card: &C,
    grab: Point<Pixels>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<Dragging<C>> {
    let size = SIZES.with(|sizes| sizes.borrow().get(&(list, key)).copied());
    if !slides {
        let view = start(card, grab, window, cx);
        view.update(cx, |d, _| d.size = size);
        return view;
    }
    LISTS.with(|lists| {
        let mut lists = lists.borrow_mut();
        let springs = lists.remove(list).map(|l| l.springs).unwrap_or_default();
        lists.insert(
            list,
            List {
                from: key,
                to: key,
                live: true,
                rows: HashMap::new(),
                springs,
                hidden: Some(key),
            },
        );
    });
    let view = start(card, grab, window, cx);
    view.update(cx, |d, _| {
        d.row = Some((list, key));
        d.size = size;
    });
    view
}

/// The row `key` of `list`, a list that reorders by dragging `T` (`start_in`): `content`
/// slides aside while another row of the list is dragged past it. The row this returns is
/// where `on_drag` and `on_drop` go.
pub fn slot<T: 'static>(
    list: &'static str,
    key: u64,
    content: impl IntoElement,
) -> Stateful<gpui::Div> {
    let (offset, hidden) = LISTS.with(|lists| {
        let mut lists = lists.borrow_mut();
        let Some(l) = lists.get_mut(list) else {
            return (0., false);
        };
        let target = if l.live { l.shift(key) } else { 0. };
        let hidden = l.hidden == Some(key);
        let now = Instant::now();
        let spring = l
            .springs
            .entry(key)
            .or_insert_with(|| (Spring::at(0.), now));
        let dt = (now - spring.1).as_secs_f32().min(0.1);
        spring.1 = now;
        if crate::system::reduces_motion() {
            spring.0 = Spring::at(target);
        } else {
            spring.0.step(target, dt, SLIDE_STIFFNESS, SLIDE_DAMPING);
        }
        let moving = !spring.0.settled(target);
        let offset = if spring.0.settled(target) {
            target
        } else {
            spring.0.x
        };
        if moving {
            SLIDING.with(|s| s.set(true));
        } else if !l.live && offset == 0. && !hidden {
            l.springs.remove(&key);
            if l.springs.is_empty() && l.hidden.is_none() {
                lists.remove(list);
            }
        }
        (offset, hidden)
    });
    div()
        .id((list, key as usize))
        .relative()
        .on_drag_move::<T>(move |event, _, _| {
            track(list, key, event.bounds, event.event.position);
        })
        // Its size, kept for its card (`start_in`).
        .child(measure(list, key))
        .child(
            div()
                .relative()
                .top(px(offset))
                .when(hidden, |d| d.opacity(0.))
                .child(content),
        )
}

/// A row's key in its list (`slot`) from what names it, such as an account's id: the same
/// while the list changes order.
pub fn key_of(name: &str) -> u64 {
    use std::hash::{Hash as _, Hasher as _};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    name.hash(&mut hasher);
    hasher.finish()
}

/// Whether the row `key` of `list`, at `at` in its order, draws the line above it, which
/// the first row doesn't. While a row of the list is dragged the rows slide (`slot`), and
/// the one at the top isn't always the first: a row that slides up into the first place
/// drops its line, so it never shows over the group's rounded top, and the one that slides
/// down from there takes one.
pub fn lined(list: &'static str, key: u64, at: usize) -> bool {
    LISTS.with(|lists| {
        let lists = lists.borrow();
        let Some(l) = lists.get(list).filter(|l| l.live) else {
            return at > 0;
        };
        // Where each row is going: the dragged one to the gap, the others by their slide.
        let place = |k: u64| {
            let (row, shift) = if k == l.from {
                (l.rows.get(&l.to), 0.)
            } else {
                (l.rows.get(&k), l.shift(k))
            };
            row.map(|b| f32::from(b.top()) + shift)
        };
        let Some(mine) = place(key) else {
            return at > 0;
        };
        l.rows
            .keys()
            .filter_map(|&k| place(k))
            .any(|p| p < mine - 0.5)
    })
}

/// Where the row `key` of `list` is (its place, which doesn't slide), and whether the
/// pointer is over it: the gap opens there.
fn track(list: &'static str, key: u64, bounds: Bounds<Pixels>, pointer: Point<Pixels>) {
    LISTS.with(|lists| {
        let mut lists = lists.borrow_mut();
        let Some(l) = lists.get_mut(list).filter(|l| l.live) else {
            return;
        };
        l.rows.insert(key, bounds);
        if bounds.contains(&pointer) {
            l.to = key;
        } else if l.to == key {
            // Off this row: back where it was until the pointer is over another.
            l.to = l.from;
        }
    });
}

/// The rows being dragged among moved by `dy` under the `pointer`, as their list scrolled:
/// the gap opens at the row now under it, and a card let go elsewhere flies back to where
/// its row is now. Rows say where they are only as the pointer moves (`track`).
pub fn scrolled(dy: Pixels, pointer: Point<Pixels>) {
    if dy == px(0.) {
        return;
    }
    LISTS.with(|lists| {
        for l in lists.borrow_mut().values_mut().filter(|l| l.live) {
            l.scrolled(dy, pointer);
        }
    });
    LIVE.with(|live| {
        if let Some(live) = live.borrow_mut().as_mut() {
            live.scrolled += dy;
            live.from.y += dy;
        }
    });
}

/// A list's rows while one of them is dragged, and as they slide back after.
struct List {
    /// The row dragged, and the row whose place the gap is at.
    from: u64,
    to: u64,
    /// Whether the drag goes on (after it, the rows slide back to their places).
    live: bool,
    /// Each row's place, as the drag passes over the list.
    rows: HashMap<u64, Bounds<Pixels>>,
    /// Each row's slide, and when it last moved.
    springs: HashMap<u64, (Spring, Instant)>,
    /// The dragged row, hidden while its card stands in for it: as it is dragged, and until
    /// the card has settled into its place (`Ghost`).
    hidden: Option<u64>,
}

impl List {
    /// Every row moved by `dy`, and the gap with them to the row under the `pointer`, or
    /// back where it was over none (as `track` has it).
    fn scrolled(&mut self, dy: Pixels, pointer: Point<Pixels>) {
        for row in self.rows.values_mut() {
            row.origin.y += dy;
        }
        self.to = self
            .rows
            .iter()
            .find(|(_, row)| row.contains(&pointer))
            .map_or(self.from, |(&key, _)| key);
    }

    /// How far the row `key` slides: rows between the dragged one and the gap move up (or
    /// down) by the dragged row's place, the gap opening where it would go.
    fn shift(&self, key: u64) -> f32 {
        let (Some(from), Some(to), Some(at)) = (
            self.rows.get(&self.from),
            self.rows.get(&self.to),
            self.rows.get(&key),
        ) else {
            return 0.;
        };
        if self.from == self.to || key == self.from {
            return 0.;
        }
        let gap = f32::from(self.gap(from));
        let (top, from_top, to_top) = (at.top(), from.top(), to.top());
        if from_top < to_top && top > from_top && top <= to_top {
            -gap
        } else if to_top < from_top && top >= to_top && top < from_top {
            gap
        } else {
            0.
        }
    }

    /// What the dragged row takes up: from its top to the next row's (or from the one
    /// before, for the last), which counts the space between rows.
    fn gap(&self, from: &Bounds<Pixels>) -> Pixels {
        let below = self
            .rows
            .values()
            .map(|b| b.top())
            .filter(|t| *t > from.top())
            .reduce(|a, b| if b < a { b } else { a });
        let above = self
            .rows
            .values()
            .map(|b| b.top())
            .filter(|t| *t < from.top())
            .reduce(|a, b| if b > a { b } else { a });
        match (below, above) {
            (Some(below), _) => below - from.top(),
            (None, Some(above)) => from.top() - above,
            (None, None) => from.size.height,
        }
    }

    /// Where the dragged row's place will be once it is dropped on the gap.
    fn landing(&self) -> Option<Point<Pixels>> {
        let (from, to) = (self.rows.get(&self.from)?, self.rows.get(&self.to)?);
        Some(if from.top() < to.top() {
            point(to.left(), to.bottom() - from.size.height)
        } else {
            to.origin
        })
    }
}

/// A drop listener's first word: the card was taken, so it shrinks into its place instead
/// of flying back.
pub fn landed() {
    LIVE.with(|live| {
        if let Some(live) = live.borrow_mut().as_mut() {
            live.landed = true;
        }
    });
}

/// Whether the pointer is over a drop zone (`Card` shrinks there), from the zone's
/// `on_drag_move`.
pub fn over_zone(over: bool) {
    LIVE.with(|live| {
        if let Some(live) = live.borrow_mut().as_mut() {
            live.small = over;
        }
    });
}

/// The root's last child in a window where cards are dragged: it hears every button come
/// up (`release`), wherever it is, and draws the cards after their drag (`ghosts`).
pub fn layer(window: &mut Window) -> AnyElement {
    let listen = gpui::canvas(
        |_, _, _| {},
        |_, _, window, _| {
            window.on_mouse_event(|_: &gpui::MouseUpEvent, phase, window, cx| {
                if phase == gpui::DispatchPhase::Capture {
                    release(window, cx);
                }
            });
        },
    )
    .absolute()
    .size_0();
    // A list's rows drawn before this still sliding: on to the next frame.
    if SLIDING.with(|s| s.replace(false)) {
        window.request_animation_frame();
    }
    // Over the whole window, not after what is in it (where it would be out of sight).
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .child(listen)
        .children(ghosts(window))
        .into_any_element()
}

/// A button came up in `window`: a drag of this window's ends, and once the drop listeners
/// have had it, its card lands or flies back.
fn release(window: &mut Window, cx: &mut App) {
    if !cx.has_active_drag() {
        return;
    }
    let id = window.window_handle().window_id();
    if LIVE.with(|live| live.borrow().as_ref().is_none_or(|l| l.window != id)) {
        return;
    }
    window.defer(cx, move |window, _| {
        let Some(live) = LIVE.with(|live| live.borrow_mut().take()) else {
            return;
        };
        let still = crate::system::reduces_motion();
        // A list's rows: its dragged row stays hidden until its card has settled there.
        // Dropped, the list is in its new order: what slid has its new place, nothing slides.
        let gap = live.row.and_then(|(list, _)| {
            LISTS.with(|lists| {
                let mut lists = lists.borrow_mut();
                let l = lists.get_mut(list)?;
                l.live = false;
                if still {
                    l.hidden = None;
                }
                let gap = (live.landed && l.from != l.to)
                    .then(|| l.landing())
                    .flatten();
                if live.landed {
                    l.springs.clear();
                }
                gap
            })
        });
        window.refresh();
        if still {
            return;
        }
        let pointer = window.mouse_position();
        let (to, scale) = match (live.landed, live.row) {
            // Into a list's gap, as big as it was.
            (true, Some(_)) => (gap.unwrap_or(live.from), 1.),
            (true, None) if live.shrinks() => (live.at_anchor(pointer, 0.3), 0.3),
            // A row's own look keeps its shape: it fades where it is.
            (true, None) => (live.pos, 1.),
            (false, _) => (live.from, 1.),
        };
        // A row's own look settles into its place and becomes the row (turning back into it
        // from its other shape); a card dropped as a card shrinks into where it went.
        let settles = !live.scales && !(live.landed && live.shrinks());
        GHOSTS.with(|ghosts| {
            ghosts.borrow_mut().push(Ghost {
                window: id,
                paint: live.paint,
                from: (live.pos, live.scale),
                to: (to, scale),
                landed: live.landed,
                settle: settles.then(|| (Spring2::at(live.pos), Instant::now())),
                morph: live.morph,
                row: live.row,
                started: Instant::now(),
                done: false,
            })
        });
        window.refresh();
    });
}

/// The cards on their way after a drag in `window`: drawn over everything, gone once there.
fn ghosts(window: &mut Window) -> Option<AnyElement> {
    let id = window.window_handle().window_id();
    let now = Instant::now();
    let cards: Vec<AnyElement> = GHOSTS.with(|ghosts| {
        let mut ghosts = ghosts.borrow_mut();
        // Those that finished last frame: their rows show from this one.
        ghosts.retain(|g| g.window != id || !g.done);
        ghosts
            .iter_mut()
            .filter(|g| g.window == id)
            .map(|g| g.draw(now))
            .collect()
    });
    if cards.is_empty() {
        return None;
    }
    window.request_animation_frame();
    Some(
        deferred(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .children(cards),
        )
        .with_priority(100)
        .into_any_element(),
    )
}

thread_local! {
    /// The drag in progress, as its view last drew it.
    static LIVE: RefCell<Option<Live>> = const { RefCell::new(None) };
    /// Cards after a drag, landing or flying back.
    static GHOSTS: RefCell<Vec<Ghost>> = const { RefCell::new(Vec::new()) };
    /// Lists that reorder by dragging, while a row of theirs is dragged and as they settle.
    static LISTS: RefCell<HashMap<&'static str, List>> = RefCell::new(HashMap::new());
    /// The size of each list's rows as last drawn (`slot`), for their cards.
    static SIZES: RefCell<HashMap<(&'static str, u64), gpui::Size<Pixels>>> =
        RefCell::new(HashMap::new());
    /// Whether a row drawn this frame is still sliding (the window's `layer` asks for more).
    static SLIDING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

type Paint = Rc<dyn Fn(Pose) -> AnyElement>;

struct Live {
    window: WindowId,
    paint: Paint,
    anchor: Point<Pixels>,
    /// Where the card was picked up (its top left), to fly back to.
    from: Point<Pixels>,
    /// How far that place has moved since, as its list scrolled (`scrolled`).
    scrolled: Pixels,
    pos: Point<Pixels>,
    scale: f32,
    morph: f32,
    small: bool,
    landed: bool,
    row: Option<(&'static str, u64)>,
    scales: bool,
}

impl Live {
    /// The card's top left at `scale` with its anchor at `pointer`.
    fn at_anchor(&self, pointer: Point<Pixels>, scale: f32) -> Point<Pixels> {
        pointer - self.anchor * scale
    }

    /// Whether it lands by shrinking into where it was dropped (a card of its own shape,
    /// or a row turned into one over the drop zone), rather than settling as a row.
    fn shrinks(&self) -> bool {
        self.scales || self.morph > 0.
    }
}

/// The springs of a card being dragged.
struct Motion {
    /// The card's top left, in the window.
    pos: Spring2,
    scale: Spring,
    morph: Spring,
    at: Instant,
    from: Point<Pixels>,
}

impl<C: Card> Render for Dragging<C> {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let pointer = window.mouse_position();
        // GPUI puts this view with the pointer `grab` into it: the card is drawn from there.
        let origin = pointer - self.grab;
        let still = crate::system::reduces_motion();
        let (small, id) = (
            LIVE.with(|live| live.borrow().as_ref().is_some_and(|l| l.small)),
            window.window_handle().window_id(),
        );
        let scales = self.card.scales();
        let motion = self.motion.get_or_insert_with(|| Motion {
            pos: Spring2::at(origin),
            scale: Spring::at(if still || !scales { 1. } else { LIFT_FROM }),
            morph: Spring::at(0.),
            at: Instant::now(),
            from: origin,
        });
        let now = Instant::now();
        let dt = (now - motion.at).as_secs_f32().min(0.1);
        motion.at = now;
        let scale_to = if small && scales { ZONE_SCALE } else { 1. };
        let morph_to = if small && self.card.morphs() { 1. } else { 0. };
        let (pos, scale, morph, anchor) = if still {
            motion.scale = Spring::at(scale_to);
            motion.morph = Spring::at(morph_to);
            let anchor = self.card.anchor(self.grab, morph_to);
            let pos = pointer - anchor * scale_to;
            motion.pos = Spring2::at(pos);
            (pos, scale_to, morph_to, anchor)
        } else {
            motion
                .scale
                .step(scale_to, dt, SCALE_STIFFNESS, SCALE_DAMPING);
            motion
                .morph
                .step(morph_to, dt, MORPH_STIFFNESS, MORPH_DAMPING);
            let morph = motion.morph.x.clamp(0., 1.);
            // The anchor stays under the pointer as the card grows, shrinks or turns.
            let anchor = self.card.anchor(self.grab, morph);
            // Held where it was picked up: it never trails the pointer.
            let pos = pointer - anchor * motion.scale.x;
            motion.pos = Spring2::at(pos);
            if !(motion.scale.settled(scale_to) && motion.morph.settled(morph_to)) {
                window.request_animation_frame();
            }
            (pos, motion.scale.x, morph, anchor)
        };
        let pose = Pose {
            scale,
            lift: 1.,
            morph,
        };
        let card = self.card.clone();
        let (grab, size) = (self.grab, self.size);
        LIVE.with(|live| {
            let mut live = live.borrow_mut();
            let (small, landed, scrolled) = live
                .as_ref()
                .map_or((false, false, px(0.)), |l| (l.small, l.landed, l.scrolled));
            *live = Some(Live {
                window: id,
                paint: Rc::new(move |pose| card.card(pose, grab, size)),
                anchor,
                from: motion.from + point(px(0.), scrolled),
                scrolled,
                pos,
                scale,
                morph,
                small,
                landed,
                row: self.row,
                scales: self.card.scales(),
            });
        });
        // Moved by a child: GPUI places the drag view's root where it was picked up, and
        // takes no offset of its own.
        let offset = pos - origin;
        div().child(
            div()
                .absolute()
                .left(offset.x)
                .top(offset.y)
                .child(self.card.card(pose, self.grab, self.size)),
        )
    }
}

/// A card after its drag: shrinking into where it was dropped, or flying back; a row's
/// card settling into its place.
struct Ghost {
    window: WindowId,
    paint: Paint,
    from: (Point<Pixels>, f32),
    to: (Point<Pixels>, f32),
    landed: bool,
    /// A row's card: where it is on its way, on a spring, and when it last moved.
    settle: Option<(Spring2, Instant)>,
    /// The row it stands in for, shown again once it is there.
    row: Option<(&'static str, u64)>,
    /// How far it had turned into its other shape when let go (`Card::morphs`).
    morph: f32,
    started: Instant,
    /// There, drawn a last time: the row shows from the next frame, and this goes.
    done: bool,
}

impl Ghost {
    fn length(&self) -> Duration {
        if self.landed { LAND } else { RETURN }
    }

    fn draw(&mut self, now: Instant) -> AnyElement {
        let age = now - self.started;
        let (pos, scale, opacity, lift, morph, there) = match self.settle.as_mut() {
            // Moves to its place on a spring as its lift goes, so it arrives as the row.
            Some((spring, at)) => {
                let dt = (now - *at).as_secs_f32().min(0.1);
                *at = now;
                let target = self.to.0;
                spring.step_with(target, dt, SETTLE_STIFFNESS, SETTLE_DAMPING);
                let t = (age.as_secs_f32() / MORPH.as_secs_f32()).clamp(0., 1.);
                let there = (spring.settled(target) && t >= 1.) || age >= SETTLE_MAX;
                let pos = if there { target } else { spring.get() };
                let lift = if there { 0. } else { 1. - smooth(t) };
                // Back into the row's shape as it goes, if it had turned.
                let morph = if there {
                    0.
                } else {
                    self.morph * (1. - smooth(t))
                };
                (pos, 1., 1., lift, morph, there)
            }
            None => {
                let t = (age.as_secs_f32() / self.length().as_secs_f32()).clamp(0., 1.);
                let e = ease_out(t);
                let pos = lerp_point(self.from.0, self.to.0, e);
                let scale = self.from.1 + (self.to.1 - self.from.1) * e;
                // A drop fades as it shrinks; a card flying back stays until it is home.
                let opacity = if self.landed {
                    1. - e
                } else {
                    1. - ((t - 0.75) / 0.25).clamp(0., 1.)
                };
                (pos, scale, opacity, 1., self.morph, t >= 1.)
            }
        };
        if there && !self.done {
            self.done = true;
            if let Some((list, key)) = self.row {
                LISTS.with(|lists| {
                    if let Some(l) = lists.borrow_mut().get_mut(list)
                        && l.hidden == Some(key)
                    {
                        l.hidden = None;
                    }
                });
            }
        }
        div()
            .absolute()
            .left(pos.x)
            .top(pos.y)
            .opacity(opacity)
            .child((self.paint)(Pose { scale, lift, morph }))
            .into_any_element()
    }
}

/// Slow, quick, slow (smoothstep).
fn smooth(t: f32) -> f32 {
    t * t * (3. - 2. * t)
}

/// Fast at first, settling at the end (cubic).
fn ease_out(t: f32) -> f32 {
    1. - (1. - t).powi(3)
}

fn lerp_point(a: Point<Pixels>, b: Point<Pixels>, t: f32) -> Point<Pixels> {
    a + (b - a) * t
}

/// One value on a damped spring.
#[derive(Clone, Copy, Debug)]
struct Spring {
    x: f32,
    v: f32,
}

impl Spring {
    fn at(x: f32) -> Self {
        Self { x, v: 0. }
    }

    /// `dt` seconds on toward `to`, in steps short enough to stay steady.
    fn step(&mut self, to: f32, dt: f32, stiffness: f32, damping: f32) {
        let c = 2. * stiffness.sqrt() * damping;
        let mut left = dt;
        while left > 0. {
            let h = left.min(MAX_STEP);
            let a = -stiffness * (self.x - to) - c * self.v;
            self.v += a * h;
            self.x += self.v * h;
            left -= h;
        }
    }

    fn settled(&self, to: f32) -> bool {
        (self.x - to).abs() < 0.001 && self.v.abs() < 0.01
    }
}

/// A point on two springs, in pixels.
#[derive(Clone, Copy, Debug)]
struct Spring2 {
    x: Spring,
    y: Spring,
}

impl Spring2 {
    fn at(p: Point<Pixels>) -> Self {
        Self {
            x: Spring::at(f32::from(p.x)),
            y: Spring::at(f32::from(p.y)),
        }
    }

    fn step_with(&mut self, to: Point<Pixels>, dt: f32, stiffness: f32, damping: f32) {
        self.x.step(f32::from(to.x), dt, stiffness, damping);
        self.y.step(f32::from(to.y), dt, stiffness, damping);
    }

    fn get(&self) -> Point<Pixels> {
        point(px(self.x.x), px(self.y.x))
    }

    /// Within a quarter of a pixel, and all but still.
    fn settled(&self, to: Point<Pixels>) -> bool {
        (self.x.x - f32::from(to.x)).abs() < 0.25
            && (self.y.x - f32::from(to.y)).abs() < 0.25
            && self.x.v.abs() < 1.
            && self.y.v.abs() < 1.
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(tops: &[f32]) -> HashMap<u64, Bounds<Pixels>> {
        tops.iter()
            .enumerate()
            .map(|(i, top)| {
                (
                    i as u64,
                    Bounds::new(point(px(0.), px(*top)), gpui::size(px(200.), px(28.))),
                )
            })
            .collect()
    }

    fn list(from: u64, to: u64) -> List {
        List {
            from,
            to,
            live: true,
            rows: rows(&[0., 30., 60., 90., 120.]),
            springs: HashMap::new(),
            hidden: None,
        }
    }

    #[test]
    fn dragged_down_the_rows_between_move_up() {
        // Row 1 over row 3: rows 2 and 3 move up a place, the gap opens at row 3's.
        let l = list(1, 3);
        let shifts: Vec<f32> = (0..5).map(|k| l.shift(k)).collect();
        assert_eq!(shifts, [0., 0., -30., -30., 0.]);
        assert_eq!(l.landing(), Some(point(px(0.), px(90.))));
    }

    #[test]
    fn dragged_up_the_rows_between_move_down() {
        let l = list(3, 0);
        let shifts: Vec<f32> = (0..5).map(|k| l.shift(k)).collect();
        assert_eq!(shifts, [30., 30., 30., 0., 0.]);
        assert_eq!(l.landing(), Some(point(px(0.), px(0.))));
    }

    #[test]
    fn over_its_own_place_nothing_moves() {
        let l = list(2, 2);
        assert!((0..5).all(|k| l.shift(k) == 0.));
    }

    #[test]
    fn the_last_row_takes_the_space_from_the_one_before() {
        let l = list(4, 1);
        assert_eq!(l.shift(1), 30.);
    }

    #[test]
    fn scrolled_the_gap_opens_at_the_row_now_under_the_pointer() {
        // Row 1 held still over row 2, as the list scrolls up by two rows.
        let mut l = list(1, 2);
        let pointer = point(px(50.), px(70.));
        l.scrolled(px(-60.), pointer);
        assert_eq!(l.to, 4);
        assert_eq!(l.landing(), Some(point(px(0.), px(60.))));
        // Over no row, it is back where it was.
        l.scrolled(px(-60.), pointer);
        assert_eq!(l.to, 1);
    }

    /// A spring a little under-damped, as the settle and the slides are.
    const STIFF: f32 = 520.;
    const DAMP: f32 = 0.74;

    #[test]
    fn a_spring_settles_on_its_target() {
        let mut s = Spring::at(0.);
        for _ in 0..120 {
            s.step(100., 1. / 60., STIFF, DAMP);
        }
        assert!(s.settled(100.) || (s.x - 100.).abs() < 0.01, "{s:?}");
    }

    #[test]
    fn a_spring_trails_then_swings_a_little_past() {
        let mut s = Spring::at(0.);
        s.step(100., 1. / 60., STIFF, DAMP);
        // One frame in, it has only started.
        assert!(s.x > 0. && s.x < 50., "{s:?}");
        let mut most: f32 = 0.;
        for _ in 0..60 {
            s.step(100., 1. / 60., STIFF, DAMP);
            most = most.max(s.x);
        }
        // Under-damped: past the target, but only just.
        assert!(most > 100. && most < 105., "{most}");
    }

    #[test]
    fn a_slow_frame_does_not_make_it_jump() {
        let mut s = Spring::at(0.);
        s.step(100., 0.1, STIFF, DAMP);
        assert!(s.x.is_finite() && s.x < 110., "{s:?}");
    }
}

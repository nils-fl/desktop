//! Settings › General › Swipe Actions: what two fingers across a row of the message list
//! do, and whether the mouse swipes too (`swipe.rs`). Built from the window's own rows and choices; there is no Figma frame
//! for it yet.

use super::*;
use crate::swipe::{SwipeAction, Swipes};

impl SettingsWindow {
    pub(super) fn swipe_settings(&mut self, t: &Theme, cx: &mut Context<Self>) -> AnyElement {
        let swipes = self.owner.read(cx).swipes;
        let names = SwipeAction::ALL.map(SwipeAction::name);
        let names = names.each_ref().map(|name| name.as_ref());
        let place = |action: SwipeAction| {
            SwipeAction::ALL
                .iter()
                .position(|a| *a == action)
                .unwrap_or(0)
        };
        let pick = |change: fn(&mut Swipes, SwipeAction)| {
            move |this: &mut Self, i: usize, cx: &mut Context<Self>| {
                let mut next = swipes;
                change(&mut next, SwipeAction::ALL[i]);
                this.owner.update(cx, |n, cx| n.set_swipes(next, cx));
            }
        };
        let action = setting!(
            General,
            "swipe-right",
            "settings-swipe-right",
            "settings-swipe-right-detail",
            keywords = ["gestures"]
        );
        let right = self.setting_row(t, action, |id| {
            self.choice_with(
                t,
                id,
                &action.label(),
                &names,
                place(swipes.right),
                cx,
                pick(|s, a| s.right = a),
            )
        });
        let action = setting!(
            General,
            "swipe-left",
            "settings-swipe-left",
            "settings-swipe-left-detail",
            keywords = ["gestures"]
        );
        let left = self.setting_row(t, action, |id| {
            self.choice_with(
                t,
                id,
                &action.label(),
                &names,
                place(swipes.left),
                cx,
                pick(|s, a| s.left = a),
            )
        });
        let action = setting!(
            General,
            "swipe-left-full",
            "settings-swipe-left-full",
            "settings-swipe-left-full-detail",
            keywords = ["gestures"]
        );
        let left_full = self.setting_row(t, action, |id| {
            self.choice_with(
                t,
                id,
                &action.label(),
                &names,
                place(swipes.left_full),
                cx,
                pick(|s, a| s.left_full = a),
            )
        });
        // Kept with the swipes, not the settings: a switch row like `toggle`'s.
        let mouse = self.setting_row(
            t,
            setting!(
                General,
                "swipe-mouse",
                "settings-swipe-mouse",
                "settings-swipe-mouse-detail",
                keywords = ["gestures"]
            ),
            |id| {
                switch(t, id, swipes.mouse)
                    .stop(self.stops.get(id, cx).round(10.5), t)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let next = Swipes {
                            mouse: !swipes.mouse,
                            ..swipes
                        };
                        this.owner.update(cx, |n, cx| n.set_swipes(next, cx));
                    }))
            },
        );
        self.setting_group(
            t,
            setting!(
                General,
                "swipe-actions",
                "settings-swipe-actions",
                keywords = ["gestures", "trackpad"]
            ),
            group(t, None, vec![right, left, left_full, mouse]),
            cx,
        )
    }
}

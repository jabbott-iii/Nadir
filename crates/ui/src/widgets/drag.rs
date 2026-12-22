// Copyright 2026 Joseph Anthony Abbott III
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

//! Drag and drop: slots that hold an item of a payload of the game's type,
//! which the player picks up and drops onto another slot, with the pointer
//! or with the keys and a pad (roadmap M16.3, ADR-0130).

use std::hash::Hash;
use std::sync::Arc;

use nadir_core::{Rect, Vec2};
use nadir_render::{SpriteDraw, UiView};

use super::{Ui, UiPass};
use crate::id::UiId;

/// How far, in UI units, the pointer moves with the click held on a slot's
/// item before it picks the item up: less is a click.
pub const DRAG_START: f32 = 3.0;

/// What a slot holds: the game's payload, and the sprite it is drawn as, in
/// the middle of the slot, at its size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Item<T> {
    /// What the player carries when they pick the item up: the game's own
    /// value, such as an item's id and the slot it is in.
    pub payload: T,
    /// The item's look, a sprite whose texture, region, tint and size are
    /// kept; it is placed in the middle of the slot, and while carried, at
    /// the pointer or the focused widget.
    pub sprite: SpriteDraw,
}

/// A payload dropped onto a slot that accepted it: what
/// [`UiPass::slot`] returns in that pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dropped<T> {
    /// What was carried.
    pub payload: T,
    /// The slot it was picked up from.
    pub from: UiId,
}

/// How the player carries a slot's item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum By {
    /// The pointer, the click held: released on a slot, it drops there.
    Pointer,
    /// The keys or a pad, or a click: activating a slot drops there.
    Activation,
}

/// What the player carries: its payload is in [`Ui`]'s `payload`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Carry {
    /// The slot it was picked up from.
    pub(super) source: UiId,
    /// The source's focus scope, which its focus comes back to.
    pub(super) scope: UiId,
    pub(super) by: By,
    pub(super) sprite: SpriteDraw,
}

impl Ui {
    /// What the player carries, if it is a `T`: a slot's payload, picked up
    /// and not yet dropped.
    pub fn carried<T: Copy + 'static>(&self) -> Option<T> {
        self.carry?;
        self.payload.as_deref()?.downcast_ref::<T>().copied()
    }

    /// The slot that what the player carries was picked up from.
    pub fn carried_from(&self) -> Option<UiId> {
        self.carry.map(|carry| carry.source)
    }

    /// Returns what the player carries to its slot, as back does: for a
    /// screen that closes while they carry something.
    pub fn let_go(&mut self) {
        self.return_carry();
    }

    /// Ends the carry with its payload back at its slot, whose focus comes
    /// back if the keys carried it.
    pub(super) fn return_carry(&mut self) {
        if let Some(carry) = self.carry.take()
            && carry.by == By::Activation
        {
            self.layout.set_focus(carry.scope, Some(carry.source));
        }
    }
}

impl UiPass<'_> {
    /// A slot of drag and drop, of id `key`: a focusable box of `size`,
    /// holding `item`, drawn in its middle, or nothing. It returns the
    /// payload dropped onto it, in the pass it was dropped, if `accepts`
    /// said it takes it. The game then moves the item, as a command a
    /// replay records, since the pointer is not in replays (ADR-0130).
    ///
    /// - **Picking up.** Activating a slot that holds an item, by confirm
    ///   while it has the focus or by a click on it, picks the item up.
    ///   So does the click held on it and moved [`DRAG_START`] units.
    /// - **Carrying.** The item is drawn over everything, at the pointer
    ///   while the click carries it, or else on the focused widget, which
    ///   the keys and a pad move as ever; its slot draws it dimmed. A slot
    ///   under it, or focused, is drawn in
    ///   [`UiColors::accepts`](crate::UiColors::accepts) or
    ///   [`UiColors::refuses`](crate::UiColors::refuses), as `accepts`
    ///   says. While the source slot shows, it gives the payload: once it
    ///   holds no item, nothing is carried.
    /// - **Dropping.** Activating a slot, or the click that carries coming
    ///   up on one, drops there. A slot that accepts the payload returns
    ///   it; one that refuses it, the source itself, a click coming up on
    ///   no slot, back, or [`Ui::let_go`] returns the payload to its slot,
    ///   which takes the focus back if the keys carried it. A payload of
    ///   another type than `T` is refused.
    ///
    /// `accepts` is called once at most, while a `T` is carried, for a slot
    /// it is over or dropped on.
    pub fn slot<T: Copy + Send + Sync + 'static>(
        &mut self,
        key: impl Hash,
        size: Vec2,
        item: Option<Item<T>>,
        accepts: impl FnOnce(&T) -> bool,
    ) -> Option<Dropped<T>> {
        let id = self.ui.layout.id(key);
        let rect = self.place_focusable(id, size);
        let acts = self.interact(id, rect);
        let input = self.input;
        if self.ui.carry.is_some_and(|carry| carry.source == id) {
            match item {
                Some(item) => {
                    self.keep(item.payload);
                    if let Some(carry) = &mut self.ui.carry {
                        carry.sprite = item.sprite;
                    }
                }
                None => self.ui.carry = None,
            }
        }
        let mut dropped = None;
        let mut verdict = None;
        match self.ui.carry {
            Some(carry) => {
                let release = carry.by == By::Pointer && input.click.just_released && acts.inside;
                let put = carry.by == By::Activation && acts.activated;
                let over = match carry.by {
                    By::Pointer => acts.inside,
                    By::Activation => acts.focused,
                };
                if carry.source != id && (over || release || put) {
                    let carried = self.ui.carried::<T>();
                    verdict = Some(carried.is_some_and(|payload| accepts(&payload)));
                    if (release || put)
                        && verdict == Some(true)
                        && let Some(payload) = carried
                    {
                        dropped = Some(Dropped {
                            payload,
                            from: carry.source,
                        });
                    }
                }
                if release || put {
                    if dropped.is_some() {
                        self.ui.carry = None;
                    } else {
                        self.ui.return_carry();
                    }
                }
            }
            None => {
                if let Some(item) = item {
                    let pointer = input.pointer.filter(|_| acts.inside);
                    if input.click.just_pressed
                        && let Some(at) = pointer
                    {
                        self.ui.grab = Some((id, at));
                    }
                    let dragged = self.ui.grab.is_some_and(|(grab, from)| {
                        grab == id
                            && input.click.held
                            && input
                                .pointer
                                .is_some_and(|at| (at - from).length() >= DRAG_START)
                    });
                    if dragged || acts.activated {
                        self.pick_up(id, item, if dragged { By::Pointer } else { By::Activation });
                    }
                }
            }
        }
        let colors = self.style.colors;
        let color = match verdict {
            Some(true) => colors.accepts,
            Some(false) => colors.refuses,
            None => self.box_color(&acts, false),
        };
        self.quad(rect, color);
        self.focus_bar(&acts, rect);
        if let Some(item) = item {
            let mut sprite = item.sprite;
            sprite.position = rect.center() - sprite.size * 0.5;
            sprite.pivot = Vec2::ZERO;
            if self.ui.carry.is_some_and(|carry| carry.source == id) {
                sprite.color.a /= 2;
            }
            self.ui.draws.sprite(sprite);
        }
        dropped
    }

    /// Picks `item` up from the slot `id`.
    fn pick_up<T: Copy + Send + Sync + 'static>(&mut self, id: UiId, item: Item<T>, by: By) {
        self.keep(item.payload);
        self.ui.carry = Some(Carry {
            source: id,
            scope: self.ui.layout.scope(),
            by,
            sprite: item.sprite,
        });
        self.ui.grab = None;
        // The click that carries activates nothing where it comes up.
        self.ui.pressed = None;
    }

    /// Keeps `payload` as the one carried, in the memory of the last if it
    /// was a `T` too and is not shared.
    fn keep<T: Copy + Send + Sync + 'static>(&mut self, payload: T) {
        if let Some(kept) = self
            .ui
            .payload
            .as_mut()
            .and_then(Arc::get_mut)
            .and_then(|kept| kept.downcast_mut::<T>())
        {
            *kept = payload;
            return;
        }
        self.ui.payload = Some(Arc::new(payload));
    }

    /// At the end of the pass: returns what the pointer carried if the
    /// click came up on no slot, and draws what is carried over the rest.
    pub(super) fn end_carry(&mut self) {
        let Some(carry) = self.ui.carry else {
            return;
        };
        let input = self.input;
        if carry.by == By::Pointer && (!input.click.held || input.click.just_released) {
            self.ui.return_carry();
            return;
        }
        let pointer = input.pointer.filter(|_| carry.by == By::Pointer);
        let focused = self.ui.layout.focused(self.ui.scope);
        let at = pointer
            .or_else(|| {
                focused
                    .and_then(|id| self.ui.layout.rect(id))
                    .map(Rect::center)
            })
            .or_else(|| self.ui.layout.rect(carry.source).map(Rect::center));
        let Some(at) = at else {
            return;
        };
        let mut sprite = carry.sprite;
        sprite.position = at - sprite.size * 0.5;
        sprite.pivot = Vec2::ZERO;
        self.ui.draws.rise();
        self.set_view(UiView::new(self.style.scale));
        self.ui.draws.sprite(sprite);
        self.ui.draws.fall();
    }
}

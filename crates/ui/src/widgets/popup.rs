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

//! What is drawn over the rest: tooltips, modal windows and context menus
//! (roadmap M16.3, ADR-0130). A modal window or an open context menu holds
//! the focus and the pointer, from the pass after it shows until a pass
//! does not show it.

use nadir_core::{Rect, Vec2};
use nadir_render::{TextLayout, UiView};

use super::{Opened, UiPass};
use crate::anchor::{Anchor, Edge};
use crate::focus::{Direction, Wrap};
use crate::id::UiId;
use crate::layout::{Alignment, Container, Insets, Scope};

/// How many passes in a row the pointer rests on a widget, or the focus is
/// on it, before its tooltip shows: 0.5 s at the 60 Hz tick.
pub const TOOLTIP_DELAY: u32 = 30;

/// The tooltip a pass wants to show: whose, over what, and whether the
/// pointer, which wins over the focus, wants it.
#[derive(Clone, Copy, Debug)]
pub(super) struct TipWant {
    pub(super) id: UiId,
    pub(super) rect: Rect,
    pub(super) by_pointer: bool,
}

/// The modal window shown, and the scope that was active before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Modal {
    pub(super) id: UiId,
    pub(super) prior: UiId,
}

/// The open context menu.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Context {
    /// The widget whose menu it is.
    pub(super) owner: UiId,
    /// The menu's own id, its focus scope.
    pub(super) id: UiId,
    /// Where it opened: its top-left corner, kept inside the UI.
    pub(super) at: Vec2,
    /// The scope that was active before it.
    pub(super) prior: UiId,
    /// Whether this pass showed it.
    pub(super) seen: bool,
    /// Whether it closes as this pass ends.
    pub(super) closing: bool,
    /// Whether it opened in this pass.
    pub(super) fresh: bool,
}

impl UiPass<'_> {
    /// Gives the widget or container placed last a tooltip: `text`, with
    /// the font's color markup, shown in a box below it, or above it where
    /// the UI has no room below, kept inside the UI and drawn over
    /// everything else. It shows once the pointer has rested on that
    /// widget, or the active scope's focus has been on it, for
    /// [`TOOLTIP_DELAY`] passes in a row, and while it stays there; the
    /// pointer's widget wins over the focused one. No tooltip shows while
    /// the click is held or an item is carried.
    pub fn tooltip(&mut self, text: &str) {
        let Some((id, rect)) = self.last else {
            return;
        };
        if self.ui.carry.is_some() || self.input.click.held {
            return;
        }
        let hovered = self.pointer_on(rect);
        let focused = self.ui.layout.scope() == self.ui.scope
            && self.ui.layout.focused(self.ui.scope) == Some(id);
        let wanted = match self.tip {
            None => hovered || focused,
            Some(want) => hovered && !want.by_pointer,
        };
        if wanted {
            self.tip = Some(TipWant {
                id,
                rect,
                by_pointer: hovered,
            });
            self.ui.tip_text.clear();
            self.ui.tip_text.push_str(text);
        }
    }

    /// Opens a modal window of `id`: `container` as a panel
    /// ([`UiStyle::panel`](crate::UiStyle::panel)), in the middle of the UI
    /// unless it is anchored, with a focus of its own ([`Scope::Own`]),
    /// drawn over every other widget, and over a shade
    /// ([`UiColors::shade`](crate::UiColors::shade)) of the whole UI. Close
    /// it with [`UiPass::close`].
    ///
    /// From the pass after it first shows, it holds the focus: its first
    /// focusable widget has the focus at first, the keys and a pad move it
    /// among its widgets alone, and the pointer and the wheel reach only
    /// widgets inside it. It lets go at the end of the first pass that does
    /// not show it, in which the pointer still reaches no widget: the scope
    /// that was active before it is active again. Back is the game's, to
    /// close it ([`UiPass::back`]).
    pub fn modal(&mut self, id: UiId, container: Container) {
        let mut container = container;
        if container.anchor.is_none() {
            container.anchor = Some(Anchor::edge(Edge::Center, Vec2::ZERO));
        }
        container.scope = Scope::Own;
        let outer = self.ui.view;
        self.rise();
        let shade = Rect::from_min_size(Vec2::ZERO, self.ui.layout.size());
        self.quad(shade, self.style.colors.shade);
        self.popup(id, container, outer);
        self.modal_seen = Some(id);
    }

    /// A context menu of `items` for the widget placed last, which it
    /// returns the index of the item chosen from, in the pass it is chosen.
    /// The menu press ([`UiInput::menu`](crate::UiInput::menu)) opens it
    /// while that widget has the active scope's focus: at the pointer if the
    /// pointer is over the widget, else below the widget. It is a column of
    /// rows, as [`UiPass::selectable`]'s, in a panel drawn over every other
    /// widget and kept inside the UI, with a focus of its own; its id is the
    /// widget's with the key `"#menu"`.
    ///
    /// While it is open, it holds the focus as a modal window does, its
    /// first row focused at first. Choosing a row closes it as the pass
    /// ends, and so does a pass that does not call it for its widget. Back,
    /// the menu press, or a click outside it closes it at once: it is not
    /// drawn in that pass. Then the scope that was active before it is
    /// active again. One menu is open at a time.
    pub fn context_menu<S: AsRef<str>>(
        &mut self,
        items: impl IntoIterator<Item = S>,
    ) -> Option<usize> {
        let (owner, rect) = self.last?;
        let input = self.input;
        match self.ui.context {
            Some(context) if context.owner != owner => return None,
            Some(_) => {}
            None => {
                let focused = self.ui.layout.focused(self.ui.scope) == Some(owner);
                if !input.menu.just_pressed || !focused || self.ui.edit.is_some() || self.blocked()
                {
                    return None;
                }
                let at = input
                    .pointer
                    .filter(|_| self.pointer_on(rect))
                    .unwrap_or(Vec2::new(rect.min.x, rect.max.y));
                let id = owner.with("#menu");
                self.ui.layout.set_focus(id, None);
                self.ui.context = Some(Context {
                    owner,
                    id,
                    at,
                    prior: self.ui.scope,
                    seen: false,
                    closing: false,
                    fresh: true,
                });
            }
        }
        let mut context = self.ui.context?;
        let size = self
            .ui
            .layout
            .rect(context.id)
            .map_or(Vec2::ZERO, Rect::size);
        let room = self.ui.layout.size() - size;
        let at = Vec2::new(
            context.at.x.min(room.x).max(0.0),
            context.at.y.min(room.y).max(0.0),
        );
        let outside = !input
            .pointer
            .is_some_and(|pointer| Rect::from_min_size(at, size).contains(pointer));
        if input.click.just_pressed && outside && !context.fresh {
            context.closing = true;
        }
        context.seen = true;
        self.ui.context = Some(context);
        if context.closing {
            return None;
        }
        let container = Container::column()
            .anchored(Anchor::point(at, Vec2::ZERO))
            .padding(Insets::all(self.style.gap))
            .align(Alignment::Stretch)
            .scope(Scope::Own);
        let outer = self.ui.view;
        self.rise();
        self.popup(context.id, container, outer);
        let mut chosen = None;
        for (index, label) in items.into_iter().enumerate() {
            if self.selectable(index, label.as_ref(), false) {
                chosen = Some(index);
            }
        }
        self.close();
        if chosen.is_some()
            && let Some(context) = &mut self.ui.context
        {
            context.closing = true;
        }
        chosen
    }

    /// Draws what follows over the rest, in a view with no clip, until the
    /// popup or the drawing closes.
    fn rise(&mut self) {
        self.ui.draws.rise();
        self.set_view(UiView::new(self.style.scale));
    }

    /// Opens a modal window's or a context menu's panel, risen over the
    /// rest, which `outer`, the view round it, follows when it closes.
    fn popup(&mut self, id: UiId, container: Container, outer: UiView) {
        let slot = self.ui.draws.frame(
            self.style.panel,
            Rect::new(Vec2::ZERO, Vec2::ZERO),
            self.style.colors.panel,
        );
        self.ui.layout.open(id, container);
        self.ui.opened.push(Opened::Popup { id, slot, outer });
    }

    /// At the end of the pass: counts the passes the tooltip is wanted for,
    /// and draws it once they reach [`TOOLTIP_DELAY`].
    pub(super) fn end_tooltip(&mut self) {
        let Some(want) = self.tip else {
            self.ui.tip = None;
            return;
        };
        let passes = match self.ui.tip {
            Some((id, passes)) if id == want.id => passes.saturating_add(1),
            _ => 1,
        };
        self.ui.tip = Some((want.id, passes));
        if passes < TOOLTIP_DELAY {
            return;
        }
        let text = std::mem::take(&mut self.ui.tip_text);
        let padding = self.style.padding;
        let gap = self.style.gap;
        let size = self.measure.measure(&text, &TextLayout::new()) + Vec2::splat(2.0 * padding);
        let ui = self.ui.layout.size();
        let below = want.rect.max.y + gap;
        let y = if below + size.y <= ui.y {
            below
        } else {
            want.rect.min.y - gap - size.y
        };
        let corner = Vec2::new(want.rect.min.x.min(ui.x - size.x).max(0.0), y.max(0.0));
        let tip = Rect::from_min_size(corner, size);
        self.rise();
        self.ui
            .draws
            .frame(self.style.panel, tip, self.style.colors.panel);
        self.draw_text(
            corner + Vec2::splat(padding),
            &text,
            TextLayout::new(),
            self.style.colors.text,
        );
        self.ui.draws.fall();
        self.ui.tip_text = text;
    }

    /// At the end of the pass: closes the context menu if it was chosen
    /// from, closed, or not shown, or gives it the focus if it opened.
    pub(super) fn end_context(&mut self) {
        let Some(mut context) = self.ui.context else {
            return;
        };
        if context.closing || !context.seen {
            self.ui.context = None;
            if self.ui.scope == context.id {
                self.ui.scope = context.prior;
            }
            return;
        }
        if context.fresh {
            context.fresh = false;
            self.ui.scope = context.id;
            self.ui
                .layout
                .move_focus(context.id, Direction::Down, Wrap::Stop);
        }
        self.ui.context = Some(context);
    }

    /// At the end of the pass: gives a modal window shown for the first time
    /// the focus, with its first focusable widget focused, or lets go of
    /// one not shown.
    pub(super) fn end_modal(&mut self) {
        match (self.modal_seen, self.ui.modal) {
            (Some(id), Some(modal)) if modal.id == id => {}
            (Some(id), shown) => {
                let prior = shown.map_or(self.ui.scope, |modal| modal.prior);
                self.ui.modal = Some(Modal { id, prior });
                self.ui.scope = id;
                self.ui.layout.set_focus(id, None);
                self.ui.layout.move_focus(id, Direction::Down, Wrap::Stop);
            }
            (None, Some(modal)) => {
                self.ui.modal = None;
                if self.ui.scope == modal.id {
                    self.ui.scope = modal.prior;
                }
            }
            (None, None) => {}
        }
    }
}

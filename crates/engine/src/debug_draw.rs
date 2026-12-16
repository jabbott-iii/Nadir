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

//! Debug drawing for games, in development builds (feature `dev`; roadmap
//! M14.7, from `docs/space-fleet-games.md`, G21, ADR-0104): the
//! [`DebugDraw`] resource, whose overlays a game adds with
//! [`App::add_debug_overlay`](crate::App::add_debug_overlay), each a
//! checkbox in the debug drawing's window (F4), and whose marks the debug
//! tools draw into the frame as F4's own overlays are drawn. A module of
//! its own, apart from the debug UI, because games use it: the debug UI's
//! module is the engine's.

use std::fmt::{self, Write as _};
use std::mem;

use nadir_core::{Color, Rect, Vec2};

/// Where a mark's points are.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DebugSpace {
    /// In the world, in world pixels, as sprites are: the mark moves with
    /// the camera.
    #[default]
    World,
    /// On the screen, in the UI's units of its default view
    /// ([`UiScale::Pixel(1)`](crate::render::UiScale::Pixel)): the virtual
    /// image's pixels, from its top-left corner. The mark stays put as the
    /// camera moves.
    Screen,
}

/// How long a mark is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DebugLifetime {
    /// In the frame it is made in, and no other: for a frame system, which
    /// draws its marks again each frame. A tick system's mark of one frame
    /// is missing from the frames that run no tick, when frames come faster
    /// than ticks.
    #[default]
    Frame,
    /// In every frame until this many ticks have started after it was made,
    /// at least one: a tick system's mark of `Ticks(1)` is drawn until its
    /// next tick, which draws it again, and one of `Ticks(60)` for about a
    /// second. While the game's time is paused (F5), no tick starts, and
    /// the mark stays; a step (F6) starts one.
    Ticks(u32),
}

/// A game's debug drawing, in development builds (feature `dev`): lines,
/// arrows, circles, arcs, rectangles and texts, in the world or on the
/// screen, each for a frame or a number of ticks, drawn over the game
/// while the debug drawing's window (F4) is open and their overlay's
/// checkbox in it is ticked. A resource of the [`App`](crate::App)'s.
///
/// - A game names its overlays with
///   [`App::add_debug_overlay`](crate::App::add_debug_overlay): each is a
///   checkbox in F4's window, under the engine's own, ticked at first.
/// - A system takes a pen for an overlay with [`DebugDraw::pen`], which
///   gives none while the overlay is not drawn, and draws with it: a
///   [`DebugPen`] in the world, for one frame, until told otherwise.
/// - A mark is drawn as F4's overlays are (roadmap M15.5, ADR-0125): its
///   lines as render's strips of the debug UI's white texel, a pixel of
///   the window wide at any zoom, in the frame's UI over the game's image,
///   after the game's UI and behind the debug UI's windows; its texts in
///   the debug UI's font, a font pixel a world pixel in the world, and in
///   the UI's default view on the screen. A world mark wholly outside the
///   camera's view is left out.
/// - A mark is drawn where the game puts it: a tick system's at the tick's
///   places, which sprites are drawn between (`alpha`), so it may lead
///   them by a fraction of a tick.
/// - Once F4's window is closed or the overlay unticked, its marks are
///   dropped, those of many ticks too. The resource keeps its buffers, so
///   a frame that draws what the last one did allocates nothing.
///
/// Builds without `dev` have no such type: a game's systems that draw are
/// added under `#[cfg(feature = "dev")]`, behind a `dev` feature of the
/// game's own that turns on the engine's.
///
/// ```
/// # #[cfg(feature = "dev")]
/// # {
/// use nadir::prelude::*;
/// use nadir::{DebugDraw, DebugLifetime};
///
/// /// Where an AI ship wants to go.
/// struct Wish(Vec2);
///
/// impl Component for Wish {}
///
/// fn draw_wishes(world: &World, _: &Tick) {
///     let mut draw = world.resource_mut::<DebugDraw>();
///     let Some(mut pen) = draw.pen("wishes") else {
///         return;
///     };
///     pen.lifetime(DebugLifetime::Ticks(1));
///     let transforms = world.read::<Transform>();
///     for (entity, wish) in world.read::<Wish>().iter() {
///         if let Some(at) = transforms.get(entity) {
///             let at = at.position;
///             pen.arrow(at, at + wish.0 * 16.0, Color::rgb(120, 255, 120));
///         }
///     }
/// }
///
/// let mut app = App::new(Config::default())
///     .add_debug_overlay("wishes")
///     .add_fixed_system(FixedStage::PostMovement, "draw_wishes", draw_wishes);
/// app.world_mut().register::<Wish>();
/// # }
/// ```
#[derive(Debug)]
pub struct DebugDraw {
    /// The game's overlays, in the order added.
    overlays: Vec<Overlay>,
    /// Whether F4's window is open, with the debug UI made to draw in.
    shown: bool,
    /// The marks to draw, in the order made.
    marks: Vec<Mark>,
    /// The texts of the marks, one after another, and the buffer they move
    /// into when marks go.
    text: String,
    spare: String,
}

/// An overlay of the game's: its name, and whether its box is ticked.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Overlay {
    pub(crate) name: &'static str,
    pub(crate) ticked: bool,
}

/// A mark to draw.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Mark {
    /// Its overlay, an index in the overlays.
    overlay: usize,
    pub(crate) space: DebugSpace,
    /// The ticks left to start before it goes, at least one; or `None`,
    /// for a frame.
    ticks: Option<u32>,
    pub(crate) color: Color,
    pub(crate) kind: MarkKind,
}

/// What a mark draws.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum MarkKind {
    Line {
        from: Vec2,
        to: Vec2,
    },
    Arrow {
        from: Vec2,
        to: Vec2,
    },
    Circle {
        center: Vec2,
        radius: f32,
    },
    Arc {
        center: Vec2,
        radius: f32,
        start: f32,
        sweep: f32,
    },
    Rect(Rect),
    /// A text whose top-left corner is at `at`, the bytes `start..end` of
    /// the resource's texts.
    Text {
        at: Vec2,
        start: usize,
        end: usize,
    },
}

impl DebugDraw {
    /// No overlays and no marks, with F4's window closed.
    pub(crate) fn new() -> Self {
        Self {
            overlays: Vec::new(),
            shown: false,
            marks: Vec::new(),
            text: String::new(),
            spare: String::new(),
        }
    }

    /// Adds the overlay `name`, ticked; returns whether it is new, as one
    /// of a name already there is not added again.
    pub(crate) fn add_overlay(&mut self, name: &'static str) -> bool {
        if self.overlays.iter().any(|overlay| overlay.name == name) {
            return false;
        }
        self.overlays.push(Overlay { name, ticked: true });
        true
    }

    /// A pen that draws in the overlay `name`, or `None` while it draws
    /// nothing: F4's window is closed, the overlay's box is not ticked, or
    /// the game added no overlay of that name. A system that draws asks for
    /// it each time it runs, and skips the work of its marks when it gets
    /// none.
    pub fn pen(&mut self, overlay: &str) -> Option<DebugPen<'_>> {
        let index = self
            .overlays
            .iter()
            .position(|added| added.name == overlay)?;
        if !self.is_on(index) {
            return None;
        }
        Some(DebugPen {
            draw: self,
            overlay: index,
            space: DebugSpace::World,
            lifetime: DebugLifetime::Frame,
        })
    }

    /// Whether the overlay at `index` draws: F4's window is open and its
    /// box ticked.
    fn is_on(&self, index: usize) -> bool {
        self.shown && self.overlays.get(index).is_some_and(|added| added.ticked)
    }

    /// The overlays, for F4's window to tick.
    pub(crate) fn overlays_mut(&mut self) -> &mut [Overlay] {
        &mut self.overlays
    }

    /// Sets whether F4's window is open, with a debug UI to draw in.
    pub(crate) fn set_shown(&mut self, shown: bool) {
        self.shown = shown;
    }

    /// The marks of the overlays that draw, with their texts: the texts'
    /// marks are [`MarkKind::Text`], whose text is the `&str`, empty for
    /// the other marks.
    pub(crate) fn marks(&self) -> impl Iterator<Item = (&Mark, &str)> + '_ {
        self.marks
            .iter()
            .filter(|mark| self.is_on(mark.overlay))
            .map(|mark| {
                let text = match mark.kind {
                    MarkKind::Text { start, end, .. } => self.text.get(start..end).unwrap_or(""),
                    _ => "",
                };
                (mark, text)
            })
    }

    /// As a tick starts: counts it off each mark of ticks, and drops the
    /// marks whose ticks are over.
    pub(crate) fn start_tick(&mut self) {
        let before = self.marks.len();
        self.marks.retain_mut(|mark| match &mut mark.ticks {
            Some(ticks) => {
                *ticks -= 1;
                *ticks > 0
            }
            None => true,
        });
        if self.marks.len() != before {
            self.compact();
        }
    }

    /// After a frame is drawn: drops its marks of one frame, and those of
    /// the overlays that no longer draw.
    pub(crate) fn end_frame(&mut self) {
        let before = self.marks.len();
        let (shown, overlays) = (self.shown, &self.overlays);
        self.marks.retain(|mark| {
            mark.ticks.is_some() && shown && overlays.get(mark.overlay).is_some_and(|o| o.ticked)
        });
        if self.marks.len() != before {
            self.compact();
        }
    }

    /// Moves the texts of the marks left into the spare buffer, in order,
    /// and swaps the two, so that the texts of dropped marks go: with no
    /// allocation once the buffers have held as much.
    fn compact(&mut self) {
        self.spare.clear();
        for mark in &mut self.marks {
            if let MarkKind::Text { start, end, .. } = &mut mark.kind {
                let at = self.spare.len();
                self.spare
                    .push_str(self.text.get(*start..*end).unwrap_or(""));
                (*start, *end) = (at, self.spare.len());
            }
        }
        mem::swap(&mut self.text, &mut self.spare);
    }
}

/// Draws marks in one overlay of [`DebugDraw`], from
/// [`DebugDraw::pen`]: in the world, for one frame, until
/// [`DebugPen::space`] and [`DebugPen::lifetime`] say otherwise. Each
/// drawing method returns the pen, to draw the next mark.
///
/// Angles are in radians, clockwise on screen from +X, as
/// [`Vec2::from_angle`] gives them, and the points in the pen's space. A
/// mark's lines are a pixel of the window wide, whatever the zoom: a
/// circle or an arc is one strip, with as many sides as its size needs.
#[derive(Debug)]
pub struct DebugPen<'a> {
    draw: &'a mut DebugDraw,
    overlay: usize,
    space: DebugSpace,
    lifetime: DebugLifetime,
}

impl DebugPen<'_> {
    /// Draws the marks after it in `space`.
    pub fn space(&mut self, space: DebugSpace) -> &mut Self {
        self.space = space;
        self
    }

    /// Draws the marks after it for `lifetime`.
    pub fn lifetime(&mut self, lifetime: DebugLifetime) -> &mut Self {
        self.lifetime = lifetime;
        self
    }

    /// A line from `from` to `to`. One of no length draws nothing.
    pub fn line(&mut self, from: Vec2, to: Vec2, color: Color) -> &mut Self {
        self.mark(color, MarkKind::Line { from, to })
    }

    /// An arrow from `from` to `to`: a line, and a head at `to` of two
    /// lines 4 virtual pixels long, or half the arrow's length if that is
    /// shorter. One of no length draws nothing.
    pub fn arrow(&mut self, from: Vec2, to: Vec2, color: Color) -> &mut Self {
        self.mark(color, MarkKind::Arrow { from, to })
    }

    /// A circle around `center`.
    pub fn circle(&mut self, center: Vec2, radius: f32, color: Color) -> &mut Self {
        self.mark(color, MarkKind::Circle { center, radius })
    }

    /// The part of a circle around `center` from the angle `start`,
    /// `sweep` radians clockwise, or counterclockwise where `sweep` is
    /// negative: at most a whole turn. Only the curve: a sector's two
    /// radii are lines of their own.
    pub fn arc(
        &mut self,
        center: Vec2,
        radius: f32,
        start: f32,
        sweep: f32,
        color: Color,
    ) -> &mut Self {
        let kind = MarkKind::Arc {
            center,
            radius,
            start,
            sweep,
        };
        self.mark(color, kind)
    }

    /// The outline of `rect`, inside it, its corners on whole virtual
    /// pixels; filled where it is too thin for two edges.
    pub fn rect(&mut self, rect: Rect, color: Color) -> &mut Self {
        self.mark(color, MarkKind::Rect(rect))
    }

    /// The text `text` formats, its top-left corner at `at`, in the debug
    /// UI's font, with no markup: `pen.text(at, color, format_args!("{hp}
    /// hp"))` allocates nothing once the resource has held as much text. A
    /// text whose formatting fails is left out.
    pub fn text(&mut self, at: Vec2, color: Color, text: impl fmt::Display) -> &mut Self {
        let draw = &mut *self.draw;
        let start = draw.text.len();
        if write!(draw.text, "{text}").is_err() {
            draw.text.truncate(start);
            return self;
        }
        let end = draw.text.len();
        self.mark(color, MarkKind::Text { at, start, end })
    }

    fn mark(&mut self, color: Color, kind: MarkKind) -> &mut Self {
        let ticks = match self.lifetime {
            DebugLifetime::Frame => None,
            DebugLifetime::Ticks(ticks) => Some(ticks.max(1)),
        };
        self.draw.marks.push(Mark {
            overlay: self.overlay,
            space: self.space,
            ticks,
            color,
            kind,
        });
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: Color = Color::rgb(255, 0, 0);

    /// A resource with the overlays `ai` and `paths`, shown.
    fn shown() -> DebugDraw {
        let mut draw = DebugDraw::new();
        assert!(draw.add_overlay("ai"));
        assert!(draw.add_overlay("paths"));
        draw.set_shown(true);
        draw
    }

    /// The marks drawn, with their texts.
    fn drawn(draw: &DebugDraw) -> Vec<(Mark, String)> {
        draw.marks()
            .map(|(mark, text)| (*mark, text.to_string()))
            .collect()
    }

    #[test]
    fn an_overlay_of_a_name_already_there_is_not_added_again() {
        let mut draw = shown();
        assert!(!draw.add_overlay("ai"));
        let names: Vec<_> = draw.overlays_mut().iter().map(|o| o.name).collect();
        assert_eq!(names, ["ai", "paths"]);
    }

    #[test]
    fn a_pen_is_given_only_while_the_window_is_open_and_the_box_ticked() {
        let mut draw = DebugDraw::new();
        draw.add_overlay("ai");
        assert!(draw.pen("ai").is_none(), "the window is closed");
        draw.set_shown(true);
        assert!(draw.pen("ai").is_some());
        assert!(draw.pen("unknown").is_none(), "no such overlay");
        draw.overlays_mut()[0].ticked = false;
        assert!(draw.pen("ai").is_none(), "unticked");
    }

    #[test]
    fn a_pen_draws_in_the_world_for_a_frame_until_told_otherwise() {
        let mut draw = shown();
        let (a, b) = (Vec2::new(1.0, 2.0), Vec2::new(3.0, 4.0));
        draw.pen("ai")
            .expect("on")
            .line(a, b, RED)
            .space(DebugSpace::Screen)
            .lifetime(DebugLifetime::Ticks(3))
            .rect(Rect::new(a, b), RED);
        let marks: Vec<_> = drawn(&draw).into_iter().map(|(mark, _)| mark).collect();
        assert_eq!(
            marks,
            [
                Mark {
                    overlay: 0,
                    space: DebugSpace::World,
                    ticks: None,
                    color: RED,
                    kind: MarkKind::Line { from: a, to: b },
                },
                Mark {
                    overlay: 0,
                    space: DebugSpace::Screen,
                    ticks: Some(3),
                    color: RED,
                    kind: MarkKind::Rect(Rect::new(a, b)),
                },
            ]
        );
    }

    #[test]
    fn a_mark_of_a_frame_goes_after_its_frame_and_one_of_ticks_once_they_start() {
        let mut draw = shown();
        let mut pen = draw.pen("ai").expect("on");
        pen.circle(Vec2::ZERO, 1.0, RED);
        pen.lifetime(DebugLifetime::Ticks(2))
            .circle(Vec2::ZERO, 2.0, RED);
        pen.lifetime(DebugLifetime::Ticks(0))
            .circle(Vec2::ZERO, 3.0, RED);
        let radii = |draw: &DebugDraw| -> Vec<f32> {
            draw.marks()
                .map(|(mark, _)| match mark.kind {
                    MarkKind::Circle { radius, .. } => radius,
                    _ => f32::NAN,
                })
                .collect()
        };
        assert_eq!(radii(&draw), [1.0, 2.0, 3.0]);
        draw.end_frame();
        assert_eq!(radii(&draw), [2.0, 3.0], "a frame is over");
        draw.end_frame();
        assert_eq!(radii(&draw), [2.0, 3.0], "frames with no tick");
        draw.start_tick();
        assert_eq!(radii(&draw), [2.0], "0 ticks last as 1");
        draw.end_frame();
        assert_eq!(radii(&draw), [2.0]);
        draw.start_tick();
        assert!(radii(&draw).is_empty(), "2 ticks have started");
    }

    #[test]
    fn the_marks_of_an_overlay_that_stops_drawing_are_dropped() {
        let mut draw = shown();
        for overlay in ["ai", "paths"] {
            let mut pen = draw.pen(overlay).expect("on");
            pen.lifetime(DebugLifetime::Ticks(100))
                .line(Vec2::ZERO, Vec2::ONE, RED);
        }
        draw.overlays_mut()[1].ticked = false;
        assert_eq!(drawn(&draw).len(), 1, "an unticked overlay's are not drawn");
        draw.end_frame();
        draw.overlays_mut()[1].ticked = true;
        let overlays: Vec<_> = drawn(&draw).iter().map(|(m, _)| m.overlay).collect();
        assert_eq!(overlays, [0], "and are gone once the frame ends");
        draw.set_shown(false);
        assert!(drawn(&draw).is_empty());
        draw.end_frame();
        draw.set_shown(true);
        assert!(drawn(&draw).is_empty(), "closing the window drops them all");
    }

    #[test]
    fn texts_keep_their_own_words_as_the_marks_around_them_go() {
        let mut draw = shown();
        let mut pen = draw.pen("ai").expect("on");
        pen.text(Vec2::ZERO, RED, "gone");
        pen.lifetime(DebugLifetime::Ticks(2))
            .text(Vec2::ONE, RED, format_args!("{} hp", 12));
        pen.lifetime(DebugLifetime::Ticks(1))
            .text(Vec2::ONE, RED, "");
        pen.lifetime(DebugLifetime::Ticks(5))
            .text(Vec2::ONE, RED, "x");
        let texts = |draw: &DebugDraw| -> Vec<String> {
            drawn(draw).into_iter().map(|(_, text)| text).collect()
        };
        assert_eq!(texts(&draw), ["gone", "12 hp", "", "x"]);
        draw.end_frame();
        assert_eq!(texts(&draw), ["12 hp", "", "x"]);
        draw.start_tick();
        assert_eq!(texts(&draw), ["12 hp", "x"]);
        draw.start_tick();
        assert_eq!(texts(&draw), ["x"]);
        assert_eq!(draw.text, "x", "the dropped texts' bytes are gone too");
    }

    /// Formats nothing, and fails.
    struct Failing;

    impl fmt::Display for Failing {
        fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
            out.write_str("half")?;
            Err(fmt::Error)
        }
    }

    #[test]
    fn a_text_whose_formatting_fails_is_left_out() {
        let mut draw = shown();
        draw.pen("ai")
            .expect("on")
            .text(Vec2::ZERO, RED, "kept")
            .text(Vec2::ZERO, RED, Failing);
        let texts: Vec<_> = drawn(&draw).into_iter().map(|(_, text)| text).collect();
        assert_eq!(texts, ["kept"]);
        assert_eq!(draw.text, "kept");
    }
}

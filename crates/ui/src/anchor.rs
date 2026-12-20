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

//! Anchors: where a container that leaves its parent's flow goes, at an
//! edge of the screen or at a point, such as a ship's place in the world.

use nadir_core::Vec2;
use nadir_render::{UiSpace, WorldToScreen};

/// A point of the UI's edges or its middle, for [`Anchor::edge`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Edge {
    /// The top-left corner.
    TopLeft,
    /// The middle of the top edge.
    Top,
    /// The top-right corner.
    TopRight,
    /// The middle of the left edge.
    Left,
    /// The middle of the UI.
    Center,
    /// The middle of the right edge.
    Right,
    /// The bottom-left corner.
    BottomLeft,
    /// The middle of the bottom edge.
    Bottom,
    /// The bottom-right corner.
    BottomRight,
}

impl Edge {
    /// Where it is, as a fraction of the UI's size from its top-left
    /// corner: (0, 0) for [`Edge::TopLeft`], (1, 1) for
    /// [`Edge::BottomRight`].
    pub fn fraction(self) -> Vec2 {
        match self {
            Self::TopLeft => Vec2::new(0.0, 0.0),
            Self::Top => Vec2::new(0.5, 0.0),
            Self::TopRight => Vec2::new(1.0, 0.0),
            Self::Left => Vec2::new(0.0, 0.5),
            Self::Center => Vec2::new(0.5, 0.5),
            Self::Right => Vec2::new(1.0, 0.5),
            Self::BottomLeft => Vec2::new(0.0, 1.0),
            Self::Bottom => Vec2::new(0.5, 1.0),
            Self::BottomRight => Vec2::new(1.0, 1.0),
        }
    }
}

/// Where a container goes when it leaves its parent's flow
/// ([`Container::anchored`](crate::Container::anchored)): a point of the
/// UI, with a point of the container on it. Sizes and points are in UI
/// units, from the UI's top-left corner, +Y down.
///
/// ```
/// use nadir_core::Vec2;
/// use nadir_ui::{Anchor, Edge};
///
/// // 4 units in from the top-right corner.
/// let corner = Anchor::edge(Edge::TopRight, Vec2::new(-4.0, 4.0));
/// // The middle of a label's bottom edge on (120, 80).
/// let over = Anchor::point(Vec2::new(120.0, 80.0), Vec2::new(0.5, 1.0));
/// # let _ = (corner, over);
/// ```
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Anchor {
    /// The point of the UI at `at`, a fraction of its size from its
    /// top-left corner, with the container's point at the same fraction of
    /// its own size on it, moved by `offset`: at (1, 0), the container's
    /// top-right corner on the UI's. So a container stays inside the UI at
    /// each edge, and an offset of 0 puts it against that edge.
    Screen {
        /// The fraction of the UI's size, and of the container's.
        at: Vec2,
        /// How far the container moves from there.
        offset: Vec2,
    },
    /// The UI point `at`, with the container's point at `pivot`, a
    /// fraction of its size, on it: a pivot of (0.5, 1) puts the middle
    /// of its bottom edge there.
    Point {
        /// The point.
        at: Vec2,
        /// The fraction of the container's size that goes on it.
        pivot: Vec2,
    },
}

impl Anchor {
    /// At `edge` of the UI, the container's own point of that edge on it,
    /// moved by `offset`: a negative x moves in from the right edge.
    pub fn edge(edge: Edge, offset: Vec2) -> Self {
        Self::Screen {
            at: edge.fraction(),
            offset,
        }
    }

    /// The UI point `at`, with the container's point at `pivot`, a fraction
    /// of its size, on it.
    pub fn point(at: Vec2, pivot: Vec2) -> Self {
        Self::Point { at, pivot }
    }

    /// The UI point that the world point `world` is drawn at, with the
    /// container's point at `pivot` on it: a label over a ship. `to_screen`
    /// maps the world onto the output as the camera shows it
    /// ([`Renderer::world_to_screen`](nadir_render::Renderer::world_to_screen)
    /// does the same), and `space` maps the output's pixels into the UI's
    /// units ([`UiSpace::to_ui`]). A world point off the screen gives a
    /// point off the UI.
    pub fn world(world: Vec2, to_screen: &WorldToScreen, space: &UiSpace, pivot: Vec2) -> Self {
        Self::Point {
            at: space.to_ui(to_screen.point(world)),
            pivot,
        }
    }

    /// Where a container of `size` anchored here goes in a UI of `ui`: its
    /// top-left corner.
    pub(crate) fn place(self, ui: Vec2, size: Vec2) -> Vec2 {
        match self {
            // As `(ui - size) * at + offset`, so that a middle is half of
            // what the container leaves, as a column centered by hand is.
            Self::Screen { at, offset } => (ui - size) * at + offset,
            Self::Point { at, pivot } => at - size * pivot,
        }
    }
}

#[cfg(test)]
mod tests {
    use nadir_core::{UVec2, Vec2};
    use nadir_render::{Camera2D, UiScale, UiSpace, WorldToScreen};

    use super::*;

    const UI: Vec2 = Vec2::new(480.0, 270.0);
    const SIZE: Vec2 = Vec2::new(100.0, 40.0);

    #[test]
    fn each_edge_puts_the_same_point_of_the_container_on_it() {
        let place = |edge| Anchor::edge(edge, Vec2::ZERO).place(UI, SIZE);
        assert_eq!(place(Edge::TopLeft), Vec2::new(0.0, 0.0));
        assert_eq!(place(Edge::Top), Vec2::new(190.0, 0.0));
        assert_eq!(place(Edge::TopRight), Vec2::new(380.0, 0.0));
        assert_eq!(place(Edge::Left), Vec2::new(0.0, 115.0));
        assert_eq!(place(Edge::Center), Vec2::new(190.0, 115.0));
        assert_eq!(place(Edge::Right), Vec2::new(380.0, 115.0));
        assert_eq!(place(Edge::BottomLeft), Vec2::new(0.0, 230.0));
        assert_eq!(place(Edge::Bottom), Vec2::new(190.0, 230.0));
        assert_eq!(place(Edge::BottomRight), Vec2::new(380.0, 230.0));
    }

    #[test]
    fn an_offset_moves_the_container_from_its_edge() {
        let inset = Anchor::edge(Edge::BottomRight, Vec2::new(-4.0, -6.0));
        assert_eq!(inset.place(UI, SIZE), Vec2::new(376.0, 224.0));
        let between = Anchor::Screen {
            at: Vec2::new(0.25, 0.5),
            offset: Vec2::new(2.0, 0.0),
        };
        assert_eq!(between.place(UI, SIZE), Vec2::new(97.0, 115.0));
    }

    #[test]
    fn a_point_puts_the_pivot_on_it() {
        let at = Vec2::new(120.0, 80.0);
        assert_eq!(Anchor::point(at, Vec2::ZERO).place(UI, SIZE), at);
        assert_eq!(
            Anchor::point(at, Vec2::new(0.5, 1.0)).place(UI, SIZE),
            Vec2::new(70.0, 40.0)
        );
        assert_eq!(
            Anchor::point(at, Vec2::ONE).place(UI, SIZE),
            Vec2::new(20.0, 40.0)
        );
    }

    #[test]
    fn a_world_point_is_found_through_the_camera_and_the_ui_scale() {
        // A 480 × 270 image, scaled up 2 into 960 × 540, the camera's
        // middle on (100, 50) at zoom 1: the world point (110, 40) is 10
        // right and 10 up of the middle, at (250, 125) in the image, and
        // in pixel UI one unit is one pixel of the image.
        let resolution = UVec2::new(480, 270);
        let output = UVec2::new(960, 540);
        let camera = Camera2D {
            position: Vec2::new(100.0, 50.0),
            ..Camera2D::default()
        };
        let to_screen = WorldToScreen::new(&camera, resolution, output);
        let space = UiSpace::new(UiScale::Pixel(1), resolution, output);
        let label = Anchor::world(
            Vec2::new(110.0, 40.0),
            &to_screen,
            &space,
            Vec2::new(0.5, 1.0),
        );
        assert_eq!(
            label,
            Anchor::Point {
                at: Vec2::new(250.0, 125.0),
                pivot: Vec2::new(0.5, 1.0)
            }
        );
        // At a free scale of 3 output pixels a unit, the same point.
        let free = UiSpace::new(UiScale::Free(3.0), resolution, output);
        let Anchor::Point { at, .. } =
            Anchor::world(Vec2::new(110.0, 40.0), &to_screen, &free, Vec2::ZERO)
        else {
            panic!("a world anchor is a point");
        };
        assert!(
            at.approx_eq(Vec2::new(500.0 / 3.0, 250.0 / 3.0), 1e-4),
            "{at:?}"
        );
    }
}

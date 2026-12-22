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

//! World views: more cameras on the world, each drawn into an image of its
//! own that the UI shows, such as a minimap or a ship turning in a panel
//! (ADR-0132).

use nadir_core::{Color, LinearColor, Rect, UVec2};

use crate::{Camera2D, SortMode};

/// The most world views in a frame: one in each [`ViewSlot`].
pub const MAX_WORLD_VIEWS: usize = 4;

/// The layers of the world a view draws: any of the 256 a sprite's `u8`
/// can name.
///
/// It goes by the layer of all that has one: sprites, texts, tile layers,
/// runs of particles and strips.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ViewLayers {
    /// A bit for each layer, 64 in each word, from the lowest.
    bits: [u64; 4],
}

impl ViewLayers {
    /// Every layer.
    pub const ALL: Self = Self {
        bits: [u64::MAX; 4],
    };

    /// No layer.
    pub const NONE: Self = Self { bits: [0; 4] };

    /// The one layer `layer`.
    pub const fn only(layer: u8) -> Self {
        Self::NONE.with(layer)
    }

    /// These layers and `layer`.
    pub const fn with(self, layer: u8) -> Self {
        let mut bits = self.bits;
        bits[(layer >> 6) as usize] |= 1 << (layer & 63);
        Self { bits }
    }

    /// These layers but `layer`.
    pub const fn without(self, layer: u8) -> Self {
        let mut bits = self.bits;
        bits[(layer >> 6) as usize] &= !(1 << (layer & 63));
        Self { bits }
    }

    /// Whether `layer` is one of them.
    pub const fn contains(self, layer: u8) -> bool {
        self.bits[(layer >> 6) as usize] & (1 << (layer & 63)) != 0
    }
}

impl Default for ViewLayers {
    /// [`ViewLayers::ALL`].
    fn default() -> Self {
        Self::ALL
    }
}

/// Which of a frame's [`MAX_WORLD_VIEWS`] world views: the game gives each
/// use one of its own, such as `const MINIMAP: ViewSlot = ViewSlot::A;`.
///
/// The camera of a view and the image that shows it are set apart, the
/// first in [`WorldViews::set`] and the second in a
/// [`ViewImage`], and the slot is what ties them together.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ViewSlot {
    /// The first, which is drawn first.
    A,
    /// The second.
    B,
    /// The third.
    C,
    /// The fourth.
    D,
}

impl ViewSlot {
    /// Every slot, in the order their views are drawn.
    pub const ALL: [Self; MAX_WORLD_VIEWS] = [Self::A, Self::B, Self::C, Self::D];

    /// Its place in [`ViewSlot::ALL`], below [`MAX_WORLD_VIEWS`].
    pub const fn index(self) -> usize {
        self as usize
    }

    /// What the profiler calls it: `view A` to `view D`.
    pub const fn name(self) -> &'static str {
        match self {
            Self::A => "view A",
            Self::B => "view B",
            Self::C => "view C",
            Self::D => "view D",
        }
    }
}

/// A view of the world besides the main camera's: drawn into an image of
/// its own, which a [`ViewImage`] of the frame's [`UiList`](crate::UiList)
/// shows.
///
/// It draws the frame's world, the sprites, texts, tile layers, particles
/// and strips of [`RenderFrame`](crate::RenderFrame), as the main camera
/// does: pixel-perfect, its zoom a whole number of its image's pixels a
/// world unit.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorldView {
    /// What it looks at, and how large: its zoom is rounded to a whole
    /// number, at least 1, as the main camera's is.
    pub camera: Camera2D,
    /// The size of its image, in pixels. A larger image shows more of the
    /// world at the same zoom; one drawn into a smaller rectangle is made
    /// smaller by leaving pixels out. A view with a side of 0 is not drawn.
    pub size: UVec2,
    /// The layers it draws.
    pub layers: ViewLayers,
    /// What its image is filled with first. The UI under the image shows
    /// through where this is transparent and nothing is drawn.
    pub clear: Color,
}

impl WorldView {
    /// The view of `camera` in an image of `size` pixels: every layer, on
    /// a transparent ground.
    pub fn new(camera: Camera2D, size: UVec2) -> Self {
        Self {
            camera,
            size,
            layers: ViewLayers::ALL,
            clear: Color::TRANSPARENT,
        }
    }

    /// What it shows of the world, or `None` when its image has no pixels.
    pub(crate) fn shown(&self) -> Option<Shown> {
        (self.size.x > 0 && self.size.y > 0).then(|| Shown {
            rect: self.camera.cull_rect(self.size),
            layers: self.layers,
        })
    }
}

/// The world views of a frame
/// ([`RenderFrame::views`](crate::RenderFrame::views)): one at most in each
/// [`ViewSlot`]. [`RenderFrame::clear`](crate::RenderFrame::clear) empties
/// them, so each is set again every frame it is wanted.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct WorldViews {
    views: [Option<WorldView>; MAX_WORLD_VIEWS],
}

impl WorldViews {
    /// No views.
    pub fn new() -> Self {
        Self::default()
    }

    /// Puts `view` in `slot`, in place of the one there.
    ///
    /// The renderer draws it only if the frame's UI shows it: an image of
    /// `slot` with a pixel inside its clip.
    pub fn set(&mut self, slot: ViewSlot, view: WorldView) {
        self.views[slot.index()] = Some(view);
    }

    /// The view in `slot`.
    pub fn get(&self, slot: ViewSlot) -> Option<&WorldView> {
        self.views[slot.index()].as_ref()
    }

    /// The views, each with its slot, in the slots' order.
    pub fn iter(&self) -> impl Iterator<Item = (ViewSlot, &WorldView)> + '_ {
        ViewSlot::ALL
            .into_iter()
            .zip(&self.views)
            .filter_map(|(slot, view)| Some((slot, view.as_ref()?)))
    }

    /// Whether there are none.
    pub fn is_empty(&self) -> bool {
        self.views.iter().all(Option::is_none)
    }

    /// Takes every view away.
    pub fn clear(&mut self) {
        self.views = [None; MAX_WORLD_VIEWS];
    }
}

/// The image of a world view in the UI: what
/// [`UiList::view_image`](crate::UiList::view_image) takes.
///
/// It is drawn as a sprite of the list is, by its layer and depth and then
/// in the order pushed, in the [`UiView`](crate::UiView) set before it.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewImage {
    /// The view it shows. An image whose view the frame does not set is
    /// not drawn, and is counted in
    /// [`FrameStats::skipped`](crate::FrameStats::skipped).
    pub view: ViewSlot,
    /// Where it goes, in UI units. The view's whole image fills it, each
    /// of its texels as large as the rectangle makes it: give the view the
    /// rectangle's size, or a whole fraction of it, for square texels.
    pub rect: Rect,
    /// A tint, sRGB, multiplied with the image in linear light. Its alpha
    /// fades the image.
    pub color: Color,
    /// Higher layers are drawn in front of lower ones.
    pub layer: u8,
    /// How it is ordered within its layer, as a UI sprite is.
    pub sort: SortMode,
}

impl ViewImage {
    /// The image of `view` over `rect`: untinted, in layer 0.
    pub fn new(view: ViewSlot, rect: Rect) -> Self {
        Self {
            view,
            rect,
            color: Color::WHITE,
            layer: 0,
            sort: SortMode::YSort,
        }
    }
}

/// `color` in linear light, its channels multiplied by its alpha: as a
/// view's image holds its colors, so that it can be drawn over the UI by
/// [`BlendMode::PremultipliedAlpha`](nadir_gfx::BlendMode).
pub(crate) fn premultiplied(color: Color) -> LinearColor {
    let LinearColor { r, g, b, a } = color.to_linear();
    LinearColor::new(r * a, g * a, b * a, a)
}

/// The part of the world a camera shows, and the layers it draws.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Shown {
    /// The camera's [`cull_rect`](Camera2D::cull_rect).
    pub(crate) rect: Rect,
    pub(crate) layers: ViewLayers,
}

impl Shown {
    /// Whether something of `layer` whose box is `bounds` may draw a pixel.
    pub(crate) fn shows(&self, layer: u8, bounds: Rect) -> bool {
        self.layers.contains(layer) && self.rect.intersects(bounds)
    }
}

/// What a frame shows of the world: its camera's view, and its world
/// views'. [`RenderFrame::culling`](crate::RenderFrame::culling) makes it,
/// for leaving out what none of them sees before it is pushed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WorldCulling {
    camera: Rect,
    /// Whether any of `views` is there: most frames have none, and most of
    /// a large world misses the camera, so this is asked first.
    viewed: bool,
    views: [Option<Shown>; MAX_WORLD_VIEWS],
}

impl WorldCulling {
    pub(crate) fn new(camera: Rect, views: &WorldViews) -> Self {
        let views = views
            .views
            .map(|view| view.as_ref().and_then(WorldView::shown));
        Self {
            camera,
            viewed: views.iter().any(Option::is_some),
            views,
        }
    }

    /// Whether something of `layer` whose box is `bounds` may draw a pixel:
    /// the box overlaps the camera's [`cull_rect`](Camera2D::cull_rect), or
    /// that of a view which draws the layer.
    // Inlined into the extraction of every sprite, in another crate.
    #[inline]
    pub fn shows(&self, layer: u8, bounds: Rect) -> bool {
        bounds.intersects(self.camera) || (self.viewed && self.a_view_shows(layer, bounds))
    }

    /// Whether a view which draws `layer` overlaps `bounds`.
    fn a_view_shows(&self, layer: u8, bounds: Rect) -> bool {
        self.views
            .iter()
            .flatten()
            .any(|view| view.shows(layer, bounds))
    }
}

/// The images world views are drawn into, kept from frame to frame. `T` is
/// a render target: the device's, or a test's number.
///
/// A view takes one of its size that no other view of the frame has, so an
/// image serves whichever view needs one like it. At most
/// [`MAX_WORLD_VIEWS`] are held, those the last frame used.
#[derive(Debug)]
pub(crate) struct TargetPool<T> {
    held: Vec<(UVec2, T)>,
    /// The frame's, by slot.
    taken: [Option<T>; MAX_WORLD_VIEWS],
}

impl<T: Copy> TargetPool<T> {
    pub(crate) fn new() -> Self {
        Self {
            held: Vec::with_capacity(MAX_WORLD_VIEWS),
            taken: [None; MAX_WORLD_VIEWS],
        }
    }

    /// Gives each slot of `sizes` with a size a target that large, of those
    /// held or else made by `make`, and lets the ones no slot wants go
    /// with `free`, before any is made.
    ///
    /// # Errors
    ///
    /// The first error of `make`: the slots from its own on have no target.
    pub(crate) fn fit<C, E>(
        &mut self,
        sizes: [Option<UVec2>; MAX_WORLD_VIEWS],
        ctx: &mut C,
        mut free: impl FnMut(&mut C, T),
        mut make: impl FnMut(&mut C, UVec2) -> Result<T, E>,
    ) -> Result<(), E> {
        // The held ones wanted go to the front, in the slots' order.
        let mut kept = 0;
        self.taken = [None; MAX_WORLD_VIEWS];
        for (taken, size) in self.taken.iter_mut().zip(sizes) {
            let found = (kept..self.held.len()).find(|&index| Some(self.held[index].0) == size);
            if let Some(found) = found {
                self.held.swap(kept, found);
                *taken = Some(self.held[kept].1);
                kept += 1;
            }
        }
        for (_, target) in self.held.drain(kept..) {
            free(ctx, target);
        }
        for (taken, size) in self.taken.iter_mut().zip(sizes) {
            if let (None, Some(size)) = (&taken, size) {
                let target = make(ctx, size)?;
                self.held.push((size, target));
                *taken = Some(target);
            }
        }
        Ok(())
    }

    /// The targets held, in no order.
    #[cfg(all(test, feature = "headless-test"))]
    pub(crate) fn held(&self) -> Vec<T> {
        self.held.iter().map(|&(_, target)| target).collect()
    }

    /// The target [`TargetPool::fit`] gave `slot`.
    pub(crate) fn get(&self, slot: ViewSlot) -> Option<T> {
        self.taken[slot.index()]
    }
}

#[cfg(test)]
mod tests {
    use nadir_core::Vec2;

    use super::*;

    fn rect(x0: f32, y0: f32, x1: f32, y1: f32) -> Rect {
        Rect::new(Vec2::new(x0, y0), Vec2::new(x1, y1))
    }

    fn camera(x: f32, y: f32) -> Camera2D {
        Camera2D {
            position: Vec2::new(x, y),
            ..Camera2D::default()
        }
    }

    #[test]
    fn a_mask_holds_the_layers_put_in_it_and_no_other() {
        let picked = [0, 1, 63, 64, 127, 128, 191, 192, 255];
        let mut mask = ViewLayers::NONE;
        for layer in picked {
            assert_eq!(ViewLayers::only(layer), ViewLayers::NONE.with(layer));
            mask = mask.with(layer);
        }
        let mut inverse = ViewLayers::ALL;
        for layer in picked {
            inverse = inverse.without(layer);
        }
        for layer in 0..=u8::MAX {
            let held = picked.contains(&layer);
            assert_eq!(mask.contains(layer), held, "layer {layer}");
            assert_eq!(inverse.contains(layer), !held, "layer {layer}, inverse");
            assert_eq!(ViewLayers::only(200).contains(layer), layer == 200);
            assert!(ViewLayers::ALL.contains(layer) && !ViewLayers::NONE.contains(layer));
        }
        // Taking out a layer that is not there, or putting one in twice,
        // changes nothing.
        assert_eq!(mask.without(2), mask);
        assert_eq!(mask.with(255), mask);
        assert_eq!(ViewLayers::default(), ViewLayers::ALL);
    }

    #[test]
    fn each_slot_holds_one_view_and_a_clear_takes_them_all() {
        let mut views = WorldViews::new();
        assert!(views.is_empty());
        let (near, far) = (
            WorldView::new(camera(0.0, 0.0), UVec2::new(8, 8)),
            WorldView::new(camera(90.0, 0.0), UVec2::new(16, 8)),
        );
        views.set(ViewSlot::D, near);
        views.set(ViewSlot::B, near);
        views.set(ViewSlot::B, far);
        assert!(!views.is_empty());
        let held: Vec<(ViewSlot, WorldView)> =
            views.iter().map(|(slot, &view)| (slot, view)).collect();
        assert_eq!(held, [(ViewSlot::B, far), (ViewSlot::D, near)]);
        assert_eq!(views.get(ViewSlot::A), None);
        assert_eq!(views.get(ViewSlot::B), Some(&far));
        views.clear();
        assert_eq!(views, WorldViews::new());
    }

    #[test]
    fn the_slots_are_numbered_and_named_in_order() {
        let named = ViewSlot::ALL.map(|slot| (slot.index(), slot.name()));
        assert_eq!(
            named,
            [(0, "view A"), (1, "view B"), (2, "view C"), (3, "view D")]
        );
    }

    #[test]
    fn culling_shows_what_the_camera_or_a_view_with_the_layer_sees() {
        let mut views = WorldViews::new();
        // The camera sees -10.5 to 10.5, and the view, which draws layer 3
        // alone, 95.5 to 104.5.
        let main = camera(0.0, 0.0).cull_rect(UVec2::new(20, 20));
        let mut far = WorldView::new(camera(100.0, 0.0), UVec2::new(8, 8));
        far.layers = ViewLayers::only(3);
        views.set(ViewSlot::C, far);
        let culling = WorldCulling::new(main, &views);
        let (near, there, nowhere) = (
            rect(0.0, 0.0, 1.0, 1.0),
            rect(100.0, 0.0, 101.0, 1.0),
            rect(50.0, 0.0, 51.0, 1.0),
        );
        assert!(culling.shows(0, near) && culling.shows(3, near));
        assert!(culling.shows(3, there));
        assert!(!culling.shows(0, there), "not a layer of the view's");
        assert!(!culling.shows(3, nowhere));
        // The view's edge, half a pixel past its image.
        assert!(culling.shows(3, rect(104.4, 0.0, 110.0, 1.0)));
        assert!(!culling.shows(3, rect(104.5, 0.0, 110.0, 1.0)));

        // An image with no pixels sees nothing.
        far.size = UVec2::new(8, 0);
        views.set(ViewSlot::C, far);
        assert!(!WorldCulling::new(main, &views).shows(3, there));
        assert!(!WorldCulling::new(main, &WorldViews::new()).shows(3, there));
    }

    /// The targets made and freed, numbered from 0.
    #[derive(Default)]
    struct Targets {
        made: Vec<UVec2>,
        freed: Vec<u32>,
        /// Whether the next one made fails.
        full: bool,
    }

    /// Fits `pool` to square images of the sides `sizes`, 0 for none, and
    /// returns each slot's target.
    fn fit(
        pool: &mut TargetPool<u32>,
        targets: &mut Targets,
        sizes: [u32; 4],
    ) -> Result<[Option<u32>; 4], &'static str> {
        let sizes = sizes.map(|side| (side > 0).then(|| UVec2::splat(side)));
        pool.fit(
            sizes,
            targets,
            |targets, target| targets.freed.push(target),
            |targets, size| {
                if targets.full {
                    return Err("full");
                }
                targets.made.push(size);
                Ok(targets.made.len() as u32 - 1)
            },
        )?;
        Ok(ViewSlot::ALL.map(|slot| pool.get(slot)))
    }

    #[test]
    fn views_reuse_the_pool_s_targets_by_size_whichever_slot_they_are_in() {
        let (mut pool, mut targets) = (TargetPool::new(), Targets::default());
        // Two of one size in a frame have a target each.
        let first = fit(&mut pool, &mut targets, [8, 0, 8, 16]);
        assert_eq!(first, Ok([Some(0), None, Some(1), Some(2)]));
        // A steady frame makes none.
        assert_eq!(fit(&mut pool, &mut targets, [8, 0, 8, 16]), first);
        // Other slots of the same sizes take the same three: the 16 its
        // own, and each 8 one of the two, whichever.
        let [large, one, none, other] =
            fit(&mut pool, &mut targets, [16, 8, 0, 8]).expect("held already");
        assert_eq!((large, none), (Some(2), None));
        let mut small = [one, other];
        small.sort_unstable();
        assert_eq!(small, [Some(0), Some(1)]);
        assert_eq!(targets.made.len(), 3);
        assert_eq!(targets.freed, []);
    }

    #[test]
    fn a_target_no_view_wants_is_freed_before_another_is_made() {
        let (mut pool, mut targets) = (TargetPool::new(), Targets::default());
        assert_eq!(
            fit(&mut pool, &mut targets, [8, 16, 0, 0]),
            Ok([Some(0), Some(1), None, None])
        );
        // The 8 grew to 9: its target goes, though the next cannot be made.
        targets.full = true;
        assert_eq!(fit(&mut pool, &mut targets, [9, 16, 0, 0]), Err("full"));
        assert_eq!(targets.freed, [0]);
        assert_eq!(pool.get(ViewSlot::A), None);
        assert_eq!(pool.get(ViewSlot::B), Some(1));
        targets.full = false;
        assert_eq!(
            fit(&mut pool, &mut targets, [9, 16, 0, 0]),
            Ok([Some(2), Some(1), None, None])
        );
        // With no views, none is held.
        assert_eq!(fit(&mut pool, &mut targets, [0; 4]), Ok([None; 4]));
        targets.freed.sort_unstable();
        assert_eq!(targets.freed, [0, 1, 2]);
        assert_eq!(targets.made, [8, 16, 9].map(UVec2::splat));
    }
}

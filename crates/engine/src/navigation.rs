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

//! [`Navigation`]: paths for entities, which the engine finds each tick.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::num::NonZeroU32;
use std::sync::Arc;

use nadir_collision::{PathQueue, PathRequest, PathResult, Pathfinder, TileGrid};
use nadir_core::Vec2;
use nadir_core::time::Tick;
use nadir_ecs::{Entity, World};

use crate::{Collisions, EntityGroups, JobId, Jobs};

/// Paths for entities across the tile grid of [`Collisions`], or a grid of
/// its own: a resource whose requests the engine's system
/// `nadir::navigation` searches each tick, in the stage `PostMovement`
/// after `nadir::triggers`, expanding at most its
/// [budget](PathQueue::budget) of cells (roadmap M9.5, ADR-0069).
///
/// - A game's AI, in `Gameplay`, asks with [`request`](Self::request): a
///   path from where the entity is (its collider's center, say) to where it
///   goes, smoothed for its size. The tick's searches find it if the
///   budget lasts, the oldest request first; one not finished goes on in
///   the next tick.
/// - From the next tick's `Gameplay` on, once found, [`path`](Self::path)
///   gives it: the points to walk through, where the entity was first. A
///   newer request leaves the last path there until it is found.
/// - The paths of entities despawned are forgotten.
/// - While an entity's group is stopped ([`Groups`](crate::Groups)), its
///   request waits, in its place in the order, and its last path stays.
///
/// One made by [`in_background`](Self::in_background) searches each request
/// whole in a background job instead, whose path comes a fixed number of
/// ticks later (roadmap M16.3, ADR-0128).
///
/// Its queue holds the budget and the limit on one search
/// ([`queue_mut`](Self::queue_mut)), and F4's debug drawing draws its paths.
/// Paths see a grid's tiles only, not colliders: an entity walking one
/// slides along a collider it meets at an angle, and stops at one it meets
/// head-on, such as a tree's trunk across its path. A game whose props
/// stand in the way gives it a grid of its own with their cells solid
/// ([`set_grid`](Self::set_grid)).
pub struct Navigation {
    queue: PathQueue<Entity>,
    /// The grid paths cross, in place of the one of `Collisions`.
    grid: Option<TileGrid>,
    /// What holds the requests and the paths in place of the queue, when
    /// background jobs search.
    background: Option<Routes>,
}

impl Navigation {
    /// No requests, with the queue's [default
    /// budget](PathQueue::DEFAULT_BUDGET) and limit.
    pub fn new() -> Self {
        Self {
            queue: PathQueue::new(),
            grid: None,
            background: None,
        }
    }

    /// No requests, searching at most `budget` expansions a tick. Insert it
    /// as a resource to replace the engine's.
    pub fn with_budget(budget: u32) -> Self {
        Self {
            queue: PathQueue::with_budget(budget),
            grid: None,
            background: None,
        }
    }

    /// No requests, each to be searched whole by a background job
    /// ([`Jobs`]), at once rather than a budget of cells a tick. Insert it as
    /// a resource to replace the engine's.
    ///
    /// - A path comes `ticks` ticks after the one that asked for it, at the
    ///   start of the tick, whatever the machine: a tick whose path is not
    ///   ready waits for it. 0 counts as 1. A request made between ticks
    ///   counts as the next tick's.
    /// - Each search crosses the grid as it was at the end of the tick that
    ///   asked: a cell set since does not start it again.
    /// - A request for other ends, while an earlier one of the entity's is
    ///   searched, starts again from its own tick: an entity that asks for
    ///   other ends more often than every `ticks` ticks gets no path.
    /// - Of the queue, only its [limit](PathQueue::limit) counts.
    /// - A search under way when its entity's group is stopped goes on, and
    ///   its path comes on its tick.
    ///
    /// The searches run on the workers of
    /// [`Config::threads`](crate::Config::threads). With no workers, the
    /// default, a whole search runs in the tick its path comes on, which
    /// takes several milliseconds across a 256 × 256 grid: there, a budget
    /// spreads the time better. Each thread that searches keeps 12 bytes for
    /// each cell of the largest grid it searched, and each request
    /// allocates.
    pub fn in_background(ticks: u64) -> Self {
        Self {
            background: Some(Routes::new(ticks)),
            ..Self::new()
        }
    }

    /// Searches `grid` from the next tick on, in place of the grid of
    /// [`Collisions`]: the level's tiles with the cells of its props set
    /// solid, say. `None` goes back to the grid of `Collisions`. A search
    /// under way starts again on it, but not one in a background job. It is
    /// one grid for every group ([`Group`](crate::Group)): a game whose groups
    /// need one each gives each its own as it starts.
    pub fn set_grid(&mut self, grid: Option<TileGrid>) {
        self.grid = grid;
    }

    /// The grid of its own that it searches, if it has one.
    pub fn grid(&self) -> Option<&TileGrid> {
        self.grid.as_ref()
    }

    /// Asks for a path for `entity`, in place of its earlier request
    /// ([`PathQueue::request`]): ask again when the last path has come, or
    /// every so many ticks, not every tick.
    pub fn request(&mut self, entity: Entity, request: PathRequest) {
        match &mut self.background {
            Some(routes) => routes.request(entity, request),
            None => self.queue.request(entity, request),
        }
    }

    /// Forgets `entity`'s request and path. Whether it had either.
    pub fn cancel(&mut self, entity: Entity) -> bool {
        match &mut self.background {
            Some(routes) => routes.cancel(entity),
            None => self.queue.cancel(&entity),
        }
    }

    /// Whether a request for `entity` waits for its path.
    pub fn is_pending(&self, entity: Entity) -> bool {
        match &self.background {
            Some(routes) => routes.is_pending(entity),
            None => self.queue.is_pending(&entity),
        }
    }

    /// `entity`'s last path, found or not; `None` before the first comes.
    pub fn path(&self, entity: Entity) -> Option<PathResult<'_>> {
        match &self.background {
            Some(routes) => routes.path(entity),
            None => self.queue.result(&entity),
        }
    }

    /// Each entity with a path, and its path.
    pub fn paths(&self) -> impl Iterator<Item = (Entity, PathResult<'_>)> {
        // One of the two holds nothing.
        let routes = self.background.iter().flat_map(Routes::paths);
        self.queue.results().chain(routes)
    }

    /// The queue, for its budget and limit.
    pub fn queue(&self) -> &PathQueue<Entity> {
        &self.queue
    }

    /// The queue, to set its budget and limit.
    pub fn queue_mut(&mut self) -> &mut PathQueue<Entity> {
        &mut self.queue
    }

    /// Takes the paths that landed this tick from `jobs`.
    pub(crate) fn take_paths(&mut self, jobs: &mut Jobs) {
        if let Some(routes) = &mut self.background {
            routes.take_paths(jobs);
        }
    }
}

impl Default for Navigation {
    fn default() -> Self {
        Self::new()
    }
}

/// What a background search gives: the points to walk through, or `None` if
/// there is no path.
type Found = Option<Vec<Vec2>>;

/// The requests of a [`Navigation`] whose searches are background jobs, and
/// the paths they found.
struct Routes {
    /// How many ticks each search takes.
    ticks: u64,
    /// By entity, in an order that is the same on every run.
    by_entity: BTreeMap<(u32, NonZeroU32), Route>,
    /// The jobs of requests cancelled or replaced since the last tick.
    given_up: Vec<JobId<Found>>,
    /// The grid that the last searches started cross, which they share.
    grid: Option<Arc<TileGrid>>,
}

/// One entity's request and its last path.
struct Route {
    entity: Entity,
    request: PathRequest,
    search: Search,
    /// What the last search to end gave.
    last: Option<Found>,
}

/// How far a [`Route`]'s request is.
enum Search {
    /// Its path has come.
    Ended,
    /// It waits for this tick's `nadir::navigation`.
    Asked,
    /// This job searches it.
    UnderWay(JobId<Found>),
}

impl Routes {
    fn new(ticks: u64) -> Self {
        Self {
            ticks,
            by_entity: BTreeMap::new(),
            given_up: Vec::new(),
            grid: None,
        }
    }

    fn key(entity: Entity) -> (u32, NonZeroU32) {
        (entity.index(), entity.generation())
    }

    fn request(&mut self, entity: Entity, request: PathRequest) {
        let route = self.by_entity.entry(Self::key(entity)).or_insert(Route {
            entity,
            request,
            search: Search::Asked,
            last: None,
        });
        if let Search::UnderWay(job) = route.search {
            if route.request == request {
                return;
            }
            self.given_up.push(job);
        }
        route.request = request;
        route.search = Search::Asked;
    }

    fn cancel(&mut self, entity: Entity) -> bool {
        let Some(route) = self.by_entity.remove(&Self::key(entity)) else {
            return false;
        };
        if let Search::UnderWay(job) = route.search {
            self.given_up.push(job);
        }
        true
    }

    fn is_pending(&self, entity: Entity) -> bool {
        self.by_entity
            .get(&Self::key(entity))
            .is_some_and(|route| !matches!(route.search, Search::Ended))
    }

    fn path(&self, entity: Entity) -> Option<PathResult<'_>> {
        self.by_entity.get(&Self::key(entity))?.path()
    }

    fn paths(&self) -> impl Iterator<Item = (Entity, PathResult<'_>)> {
        self.by_entity
            .values()
            .filter_map(|route| Some((route.entity, route.path()?)))
    }

    /// Takes the paths that landed this tick from `jobs`.
    fn take_paths(&mut self, jobs: &mut Jobs) {
        for route in self.by_entity.values_mut() {
            if let Search::UnderWay(job) = route.search
                && let Some(found) = jobs.take(job)
            {
                route.last = Some(found);
                route.search = Search::Ended;
            }
        }
    }

    /// Starts a job for each request that waits, across `grid`, but those of
    /// stopped groups' entities, and gives up the jobs that no request needs
    /// any more.
    fn start(
        &mut self,
        world: &World,
        groups: &EntityGroups<'_>,
        jobs: &mut Jobs,
        grid: &TileGrid,
        limit: u32,
    ) {
        let given_up = &mut self.given_up;
        self.by_entity.retain(|_, route| {
            let stays = world.is_alive(route.entity);
            if !stays && let Search::UnderWay(job) = route.search {
                given_up.push(job);
            }
            stays
        });
        for job in given_up.drain(..) {
            jobs.cancel(job);
        }
        for route in self.by_entity.values_mut() {
            if !matches!(route.search, Search::Asked) || !groups.is_running(route.entity) {
                continue;
            }
            let shared = match &self.grid {
                Some(shared) if shared.as_ref() == grid => shared,
                // The first, or changed since the last searches started.
                _ => self.grid.insert(Arc::new(grid.clone())),
            };
            let input = (Arc::clone(shared), route.request, limit);
            route.search =
                Search::UnderWay(jobs.spawn("nadir::navigation", input, search, self.ticks));
        }
    }
}

impl Route {
    fn path(&self) -> Option<PathResult<'_>> {
        Some(match self.last.as_ref()? {
            Some(points) => PathResult::Found(points),
            None => PathResult::NotFound,
        })
    }
}

thread_local! {
    /// The memory of the searches that this thread makes.
    static FINDER: RefCell<Pathfinder> = RefCell::new(Pathfinder::new());
}

/// Searches one request across a grid, taking a limit of expansions: a
/// background job.
fn search((grid, request, limit): (Arc<TileGrid>, PathRequest, u32)) -> Found {
    FINDER.with_borrow_mut(|finder| {
        let mut points = Vec::new();
        finder
            .find(&grid, request, limit, &mut points)
            .map(|_| points)
    })
}

/// `nadir::navigation`, in the tick stage `PostMovement` after
/// `nadir::triggers`: forgets the paths of entities despawned, then
/// searches the waiting requests across the navigation's own grid, or the
/// grid of [`Collisions`], or starts their background jobs. The requests of
/// stopped groups' entities go on waiting.
pub(crate) fn navigation(world: &World, _tick: &Tick) {
    let mut navigation = world.resource_mut::<Navigation>();
    let Navigation {
        queue,
        grid,
        background,
    } = &mut *navigation;
    let collisions = world.resource::<Collisions>();
    let groups = EntityGroups::new(world);
    let grid = grid.as_ref().unwrap_or(collisions.grid());
    if let Some(routes) = background {
        let mut jobs = world.resource_mut::<Jobs>();
        routes.start(world, &groups, &mut jobs, grid, queue.limit());
        return;
    }
    queue.retain(|&entity| world.is_alive(entity));
    queue.update_where(grid, |&entity| groups.is_running(entity));
}

#[cfg(test)]
mod tests {
    use nadir_collision::{PathResult, TileGrid};
    use nadir_core::{IVec2, Vec2};

    use super::*;
    use crate::{App, Config, Transform};

    const TICK: std::time::Duration = std::time::Duration::from_nanos(16_666_667);

    #[test]
    fn a_path_asked_for_in_a_tick_comes_by_the_next() {
        let mut app = App::new(Config::default());
        let mut grid = TileGrid::new(12, 8, 16.0, Vec2::ZERO);
        for y in 0..6 {
            grid.set_solid(IVec2::new(6, y), true);
        }
        let world = app.world_mut();
        world.resource_mut::<Collisions>().set_grid(grid);
        let walker = world
            .spawn()
            .with(Transform::at(Vec2::new(24.0, 24.0)))
            .id();
        let gone = world.spawn().id();
        let request = PathRequest::new(Vec2::new(24.0, 24.0), Vec2::new(168.0, 24.0));
        {
            let mut navigation = world.resource_mut::<Navigation>();
            navigation.request(walker, request);
            navigation.request(gone, request);
            assert!(navigation.is_pending(walker));
        }
        world.despawn(gone);
        app.update(TICK, &[]);
        let navigation = app.world().resource::<Navigation>();
        assert!(!navigation.is_pending(walker));
        let Some(PathResult::Found(points)) = navigation.path(walker) else {
            panic!("a way round the wall's end");
        };
        assert_eq!(points.first(), Some(&request.from));
        assert_eq!(points.last(), Some(&request.to));
        assert!(points.iter().any(|point| point.y > 96.0), "{points:?}");
        // The despawned one's request was forgotten.
        assert_eq!(navigation.path(gone), None);
        assert_eq!(navigation.paths().count(), 1);
    }

    #[test]
    fn a_despawned_entity_s_request_spends_none_of_the_budget() {
        // 40 open cells to expand, and a budget of 40: one search a tick.
        let mut app = App::new(Config::default()).insert_resource(Navigation::with_budget(40));
        let world = app.world_mut();
        world
            .resource_mut::<Collisions>()
            .set_grid(TileGrid::new(40, 2, 16.0, Vec2::ZERO));
        let gone = world.spawn().id();
        let walker = world.spawn().id();
        let request = PathRequest::new(Vec2::new(8.0, 8.0), Vec2::new(630.0, 8.0));
        {
            let mut navigation = world.resource_mut::<Navigation>();
            navigation.request(gone, request);
            navigation.request(walker, request);
        }
        world.despawn(gone);
        app.update(TICK, &[]);
        let navigation = app.world().resource::<Navigation>();
        assert!(!navigation.is_pending(walker));
        assert_eq!(navigation.queue().len(), 1);
    }

    #[test]
    fn a_grid_of_its_own_is_searched_in_place_of_the_collisions_one() {
        let mut app = App::new(Config::default());
        let world = app.world_mut();
        world
            .resource_mut::<Collisions>()
            .set_grid(TileGrid::new(12, 1, 16.0, Vec2::ZERO));
        // Its own: a prop in cell 6, walled.
        let mut own = TileGrid::new(12, 1, 16.0, Vec2::ZERO);
        own.set_solid(IVec2::new(6, 0), true);
        let walker = world.spawn().id();
        let request = PathRequest::new(Vec2::new(8.0, 8.0), Vec2::new(180.0, 8.0));
        {
            let mut navigation = world.resource_mut::<Navigation>();
            navigation.set_grid(Some(own));
            navigation.request(walker, request);
        }
        app.update(TICK, &[]);
        assert_eq!(
            app.world().resource::<Navigation>().path(walker),
            Some(PathResult::NotFound)
        );
        // Back to the grid of `Collisions`: a way.
        {
            let mut navigation = app.world().resource_mut::<Navigation>();
            navigation.set_grid(None);
            assert!(navigation.grid().is_none());
            navigation.request(walker, request.with_clearance(Vec2::splat(1.0)));
        }
        app.update(TICK, &[]);
        let navigation = app.world().resource::<Navigation>();
        assert!(matches!(
            navigation.path(walker),
            Some(PathResult::Found(_))
        ));
    }

    #[test]
    fn the_budget_spreads_a_search_over_ticks() {
        let mut app = App::new(Config::default()).insert_resource(Navigation::with_budget(4));
        let world = app.world_mut();
        world
            .resource_mut::<Collisions>()
            .set_grid(TileGrid::new(40, 2, 16.0, Vec2::ZERO));
        let walker = world.spawn().id();
        world.resource_mut::<Navigation>().request(
            walker,
            PathRequest::new(Vec2::new(8.0, 8.0), Vec2::new(630.0, 8.0)),
        );
        // 40 cells to expand, 4 a tick.
        for _ in 0..9 {
            app.update(TICK, &[]);
            assert!(app.world().resource::<Navigation>().is_pending(walker));
        }
        app.update(TICK, &[]);
        assert!(!app.world().resource::<Navigation>().is_pending(walker));
    }

    // -- background searches -------------------------------------------------

    /// An app whose paths take `ticks` ticks in the background, on a grid of
    /// 12 × 8 cells with a wall whose way round is at the bottom.
    fn background_app(workers: usize, ticks: u64) -> App {
        let config = Config {
            threads: crate::Workers::Count(workers),
            ..Config::default()
        };
        let app = App::new(config).insert_resource(Navigation::in_background(ticks));
        let mut grid = TileGrid::new(12, 8, 16.0, Vec2::ZERO);
        for y in 0..6 {
            grid.set_solid(IVec2::new(6, y), true);
        }
        app.world().resource_mut::<Collisions>().set_grid(grid);
        app
    }

    const ACROSS: PathRequest = PathRequest::new(Vec2::new(24.0, 24.0), Vec2::new(168.0, 24.0));
    const DOWN: PathRequest = PathRequest::new(Vec2::new(24.0, 24.0), Vec2::new(24.0, 104.0));

    /// What a queue finds for `request` on the grid of `app`.
    fn queued(app: &App, request: PathRequest) -> Option<Vec<Vec2>> {
        let mut queue = PathQueue::with_budget(u32::MAX);
        queue.request(0_u64, request);
        queue.update(app.world().resource::<Collisions>().grid());
        let points = queue.result(&0).expect("searched").points();
        points.map(<[Vec2]>::to_vec)
    }

    fn ask(app: &App, entity: Entity, request: PathRequest) {
        let mut navigation = app.world().resource_mut::<Navigation>();
        navigation.request(entity, request);
    }

    /// The last path of `entity`: `None` before one has come.
    fn path(app: &App, entity: Entity) -> Option<Option<Vec<Vec2>>> {
        let navigation = app.world().resource::<Navigation>();
        let path = navigation.path(entity)?;
        Some(path.points().map(<[Vec2]>::to_vec))
    }

    fn pending(app: &App, entity: Entity) -> bool {
        app.world().resource::<Navigation>().is_pending(entity)
    }

    #[test]
    fn a_background_path_comes_on_its_tick_and_is_the_queue_s() {
        for workers in [0, 1, 4] {
            let mut app = background_app(workers, 3);
            let (one, two) = (app.world_mut().spawn().id(), app.world_mut().spawn().id());
            let across = queued(&app, ACROSS);
            assert!(across.as_ref().is_some_and(|points| points.len() > 2));
            ask(&app, one, ACROSS);
            let small = ACROSS.with_clearance(Vec2::splat(6.0));
            ask(&app, two, small);
            // Asked between ticks: the first tick starts it, and it comes
            // three later.
            for tick in 1..=3 {
                app.update(TICK, &[]);
                assert_eq!(path(&app, one), None, "tick {tick}");
                assert!(pending(&app, one));
            }
            app.update(TICK, &[]);
            assert_eq!(path(&app, one), Some(across), "{workers} workers");
            assert_eq!(path(&app, two), Some(queued(&app, small)));
            assert!(!pending(&app, one));
            let navigation = app.world().resource::<Navigation>();
            let listed: Vec<Entity> = navigation.paths().map(|(entity, _)| entity).collect();
            assert_eq!(listed, [one, two]);
            assert!(navigation.queue().is_empty());
        }
    }

    #[test]
    fn a_background_path_is_there_for_the_first_system_of_its_tick() {
        /// The ticks in which the walker had a path as the tick began.
        #[derive(Default)]
        struct Seen(Vec<u64>);

        let mut app = background_app(1, 1)
            .insert_resource(Seen::default())
            .add_fixed_system(nadir_ecs::FixedStage::Input, "see", |world, tick| {
                if world.resource::<Navigation>().paths().next().is_some() {
                    world.resource_mut::<Seen>().0.push(tick.index);
                }
            });
        let walker = app.world_mut().spawn().id();
        app.update(TICK, &[]);
        ask(&app, walker, ACROSS);
        app.update(TICK, &[]);
        app.update(TICK, &[]);
        // Ticks count from 0: asked for in the second, there in the third.
        assert_eq!(app.world().resource::<Seen>().0, [2]);
    }

    #[test]
    fn a_new_background_request_starts_again_and_the_same_one_does_not() {
        let mut app = background_app(1, 3);
        let walker = app.world_mut().spawn().id();
        ask(&app, walker, ACROSS);
        app.update(TICK, &[]);
        // The same again changes nothing: it still comes in three ticks.
        ask(&app, walker, ACROSS);
        app.update(TICK, &[]);
        app.update(TICK, &[]);
        assert_eq!(path(&app, walker), None);
        app.update(TICK, &[]);
        let across = Some(queued(&app, ACROSS));
        assert_eq!(path(&app, walker), across);

        // Other ends, twice: the last path stays until the second's comes.
        ask(&app, walker, ACROSS);
        app.update(TICK, &[]);
        ask(&app, walker, DOWN);
        for _ in 0..3 {
            app.update(TICK, &[]);
            assert_eq!(path(&app, walker), across);
            assert!(pending(&app, walker));
            // The job of the earlier ends was given up.
            assert!(under_way(&app).contains("under_way: 1"));
        }
        app.update(TICK, &[]);
        assert_eq!(path(&app, walker), Some(queued(&app, DOWN)));
        assert_ne!(path(&app, walker), across);
        assert!(!pending(&app, walker));
        // The same ends again, once they have come, are searched again.
        ask(&app, walker, DOWN);
        assert!(pending(&app, walker));
    }

    /// The jobs under way in `app`, by the [`Jobs`]' own account.
    fn under_way(app: &App) -> String {
        format!("{:?}", app.world().resource::<Jobs>())
    }

    #[test]
    fn cancelled_and_despawned_entities_leave_no_background_job() {
        let mut app = background_app(0, 5);
        let (one, two) = (app.world_mut().spawn().id(), app.world_mut().spawn().id());
        ask(&app, one, ACROSS);
        ask(&app, two, DOWN);
        app.update(TICK, &[]);
        assert!(under_way(&app).contains("under_way: 2"));
        let cancel = |entity| {
            let mut navigation = app.world().resource_mut::<Navigation>();
            navigation.cancel(entity)
        };
        assert!(cancel(one));
        assert!(!cancel(one));
        assert!(!pending(&app, one));
        app.world_mut().despawn(two);
        app.update(TICK, &[]);
        assert!(
            under_way(&app).contains("under_way: 0"),
            "{}",
            under_way(&app)
        );
        assert!(!pending(&app, two));
        for _ in 0..6 {
            app.update(TICK, &[]);
        }
        assert_eq!(path(&app, one), None);
        assert_eq!(path(&app, two), None);
        assert_eq!(app.world().resource::<Navigation>().paths().count(), 0);
    }

    #[test]
    fn a_background_search_keeps_to_the_limit_and_to_the_grid_it_began_on() {
        let mut app = background_app(1, 2);
        let walker = app.world_mut().spawn().id();
        let limit = |app: &App, limit| {
            let mut navigation = app.world().resource_mut::<Navigation>();
            navigation.queue_mut().set_limit(limit);
        };
        limit(&app, 3);
        ask(&app, walker, ACROSS);
        for _ in 0..3 {
            app.update(TICK, &[]);
        }
        assert_eq!(path(&app, walker), Some(None), "not within 3 expansions");

        limit(&app, PathQueue::<Entity>::DEFAULT_LIMIT);
        let round = queued(&app, ACROSS);
        ask(&app, walker, ACROSS);
        app.update(TICK, &[]);
        // The wall falls once the search has begun: it goes round still.
        for y in 0..6 {
            let mut collisions = app.world().resource_mut::<Collisions>();
            collisions.grid_mut().set_solid(IVec2::new(6, y), false);
        }
        let straight = queued(&app, ACROSS);
        assert_ne!(round, straight);
        app.update(TICK, &[]);
        app.update(TICK, &[]);
        assert_eq!(path(&app, walker), Some(round));
        // The next request crosses the grid as it is now.
        ask(&app, walker, ACROSS);
        for _ in 0..3 {
            app.update(TICK, &[]);
        }
        assert_eq!(path(&app, walker), Some(straight));
    }

    #[test]
    fn a_background_search_crosses_the_grid_the_game_gave() {
        let mut app = background_app(1, 1);
        let walker = app.world_mut().spawn().id();
        let own = TileGrid::new(12, 8, 16.0, Vec2::ZERO);
        let mut navigation = app.world().resource_mut::<Navigation>();
        navigation.set_grid(Some(own));
        navigation.request(walker, ACROSS);
        drop(navigation);
        app.update(TICK, &[]);
        app.update(TICK, &[]);
        assert_eq!(path(&app, walker), Some(Some(vec![ACROSS.from, ACROSS.to])));
    }
}

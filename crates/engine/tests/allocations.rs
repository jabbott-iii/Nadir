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

//! Work that must not allocate, or must stay under a bound, counted by the
//! allocation counter of the `dev` feature. The engine's own steady frame
//! is checked in `app.rs`.
#![cfg(feature = "dev")]

use std::hint::black_box;

use nadir::thread_alloc_counts;
use nadir_codec::{CodecError, Limits, json, prefab, qoi};
use nadir_ecs::{Component, World};
use nadir_scene::{MAX_EXTENDS, PrefabLibrary, ReflectContext, TypeRegistry};

/// A QOI file: the header, `body`, and the end marker.
fn qoi_file(width: u32, height: u32, body: &[u8]) -> Vec<u8> {
    let mut bytes = b"qoif".to_vec();
    bytes.extend_from_slice(&width.to_be_bytes());
    bytes.extend_from_slice(&height.to_be_bytes());
    bytes.extend_from_slice(&[4, 0]);
    bytes.extend_from_slice(body);
    bytes.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 1]);
    bytes
}

#[test]
fn a_qoi_file_too_short_for_its_size_is_refused_before_anything_is_allocated() {
    // 23 bytes that claim 8192 × 8192 pixels, 256 MiB: the largest image
    // the limits allow, with room for one run.
    let huge = qoi_file(8192, 8192, &[0xfd]);
    assert_eq!(huge.len(), 23);
    let start = thread_alloc_counts();
    let result = qoi::decode(black_box(&huge), Limits::default());
    let allocated = thread_alloc_counts().since(start);
    assert!(matches!(result, Err(CodecError::Qoi { .. })), "{result:?}");
    assert_eq!(allocated.allocations, 0, "{allocated:?}");

    // The same count sees a file that does decode allocate its pixels.
    let small = qoi_file(8, 8, &[0xfd, 0xc1]);
    let start = thread_alloc_counts();
    let image = qoi::decode(black_box(&small), Limits::default()).expect("64 pixels");
    assert!(thread_alloc_counts().since(start).bytes >= 8 * 8 * 4);
    drop(image);
}

nadir_scene::reflect_struct! {
    /// A tag that the furthest base of a chain of prefabs gives.
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    struct Tag;
}

impl Component for Tag {}

#[test]
fn an_entity_of_the_longest_prefab_chain_spawns_without_copying_the_chains_names() {
    const ENTITIES: u64 = 64;
    // The longest chain: `MAX_EXTENDS + 1` prefabs, each extending the
    // next, with names of 1,000 bytes, about as long as the asset path
    // `data/prefabs/<name>.kbj` lets a loaded prefab's be.
    let names: Vec<String> = (0..=MAX_EXTENDS)
        .map(|index| format!("{index:03}{}", "a".repeat(997)))
        .collect();
    let mut library = PrefabLibrary::new();
    for (index, name) in names.iter().enumerate() {
        let text = match names.get(index + 1) {
            Some(base) => {
                format!(r#"{{ "name": "{name}", "extends": "{base}", "components": {{}} }}"#)
            }
            None => format!(r#"{{ "name": "{name}", "components": {{ "Tag": {{}} }} }}"#),
        };
        let value = json::parse(&text, Limits::default()).expect("the test's JSON");
        let file = prefab::read(&value).expect("a prefab");
        library.insert(PrefabLibrary::path(name), file);
    }
    let chain = library.chain(&names[0]).expect("a chain");
    assert_eq!(chain.len(), MAX_EXTENDS + 1);

    let mut registry = TypeRegistry::new();
    registry.register_component::<Tag>();
    let mut world = World::new();
    registry.register_components(&mut world);
    let mut commands = world.commands();
    let mut cx = ReflectContext::new("levels/a.klvl");
    let mut spawn = || {
        library
            .spawn(&names[0], &[], &registry, &mut commands, &mut cx)
            .expect("an entity")
    };
    // A first spawn, not counted, starts the commands' buffers.
    black_box(spawn());
    let start = thread_alloc_counts();
    for _ in 0..ENTITIES {
        black_box(spawn());
    }
    let allocated = thread_alloc_counts().since(start);
    // Measured on 2026-12-08, x86_64 Linux, in the test profile: 13
    // allocations and 3,247 bytes for each entity, its own copy of its
    // prefab's name for `SpawnedFrom` among them. Following the chain
    // took 219 and 183,855 when it copied the names so far for each link:
    // 153 names of 1,000 bytes. A copy of each name once would take 17,000
    // bytes more.
    let per_entity = (allocated.allocations / ENTITIES, allocated.bytes / ENTITIES);
    assert!(
        per_entity.0 <= 24 && per_entity.1 <= 8192,
        "{per_entity:?} allocations and bytes for each entity"
    );
}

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

// The site's small enhancements (ADR-0029, ADR-0088): the scene tabs on
// Demos and Plans, which play the scene in view but never one the viewer
// paused; the filter on Features; and the roadmap's milestones, opened
// when a link names one of their tasks. Every page works without this
// file: every scene shows, one under the other, with its own controls,
// every feature shows, and every milestone opens when chosen.
(() => {
  'use strict';

  const reduceMotion = window.matchMedia('(prefers-reduced-motion: reduce)').matches;

  // The videos the viewer paused, which only the viewer plays again.
  const heldByViewer = new WeakSet();
  // The videos this script is pausing, whose pause event is not the viewer's.
  const pausing = new WeakSet();

  // Plays a video, quietly giving up where the browser will not autoplay.
  const play = (video) => {
    if (heldByViewer.has(video)) return;
    const started = video.play();
    if (started && typeof started.catch === 'function') started.catch(() => {});
  };

  const pause = (video) => {
    if (video.paused) return;
    pausing.add(video);
    video.pause();
  };

  document.querySelectorAll('video').forEach((video) => {
    video.addEventListener('pause', () => {
      if (pausing.has(video)) pausing.delete(video);
      else heldByViewer.add(video);
    });
    video.addEventListener('play', () => heldByViewer.delete(video));
  });

  // ---------- Scenes ----------
  const tabList = document.querySelector('[data-scene-tabs]');
  const scenes = [...document.querySelectorAll('[data-scene]')];
  if (tabList && scenes.length > 1) {
    const tabs = [...tabList.querySelectorAll('[role="tab"]')];
    let visible = true;

    // The scenes become the tabs' panels.
    scenes.forEach((scene) => {
      scene.setAttribute('role', 'tabpanel');
      scene.setAttribute('aria-labelledby', `tab-${scene.dataset.scene}`);
    });

    const select = (index, focus) => {
      tabs.forEach((tab, i) => {
        const on = i === index;
        tab.classList.toggle('is-active', on);
        tab.setAttribute('aria-selected', String(on));
        tab.tabIndex = on ? 0 : -1;
      });
      scenes.forEach((scene, i) => {
        const video = scene.querySelector('video');
        scene.hidden = i !== index;
        if (!video) return;
        if (i === index) {
          video.preload = 'auto';
          if (!reduceMotion && visible) play(video);
        } else {
          pause(video);
        }
      });
      if (focus) tabs[index].focus();
    };

    // The viewer chose a scene, which asks for it to play.
    const choose = (index, focus) => {
      const video = scenes[index].querySelector('video');
      if (video) heldByViewer.delete(video);
      select(index, focus);
    };

    tabs.forEach((tab, index) => {
      tab.addEventListener('click', () => choose(index, false));
      tab.addEventListener('keydown', (event) => {
        const step = { ArrowRight: 1, ArrowLeft: -1 }[event.key];
        if (event.key === 'Home' || event.key === 'End') {
          event.preventDefault();
          choose(event.key === 'Home' ? 0 : tabs.length - 1, true);
        } else if (step) {
          event.preventDefault();
          choose((index + step + tabs.length) % tabs.length, true);
        }
      });
    });

    // Plays only while the player is on screen.
    if ('IntersectionObserver' in window) {
      new IntersectionObserver((entries) => {
        visible = entries.some((entry) => entry.isIntersecting);
        const current = scenes.find((scene) => !scene.hidden);
        const video = current && current.querySelector('video');
        if (!video) return;
        if (visible && !reduceMotion) play(video);
        else pause(video);
      }).observe(tabList.closest('section') || tabList);
    }

    tabList.hidden = false;
    select(0, false);
  }
  if (reduceMotion) {
    document.querySelectorAll('video[autoplay]').forEach((video) => {
      video.removeAttribute('autoplay');
      pause(video);
    });
  }

  // ---------- Feature filter ----------
  // Shows the features whose text holds every word typed and whose status
  // the chips choose, and hides an area once none of its features show.
  // The panel stays hidden without this file, since it cannot work then.
  const filter = document.querySelector('[data-filter]');
  const items = [...document.querySelectorAll('[data-features] [data-item]')];
  if (filter && items.length) {
    const input = filter.querySelector('input');
    const status = filter.querySelector('[data-filter-status]');
    const chips = [...filter.querySelectorAll('[data-status-filter]')];
    const groups = [...document.querySelectorAll('[data-group]')];
    const empty = document.querySelector('[data-filter-empty]');
    const noun = `${filter.dataset.noun || 'item'}${items.length === 1 ? '' : 's'}`;
    // Each card's words, which hold its name, area, status, summary, and tasks.
    const words = new Map(items.map((item) => [
      item, item.textContent.toLowerCase().replace(/\s+/g, ' '),
    ]));
    let chosen = 'all';

    const apply = () => {
      const terms = input.value.toLowerCase().split(/\s+/).filter(Boolean);
      let shown = 0;
      items.forEach((item) => {
        const match = (chosen === 'all' || item.dataset.status === chosen)
          && terms.every((term) => words.get(item).includes(term));
        item.hidden = !match;
        if (match) shown += 1;
      });
      groups.forEach((group) => {
        group.hidden = !group.querySelector('[data-item]:not([hidden])');
      });
      chips.forEach((chip) => {
        const on = chip.dataset.statusFilter === chosen;
        chip.classList.toggle('is-active', on);
        chip.setAttribute('aria-pressed', String(on));
      });
      status.textContent = shown === items.length
        ? `${items.length} ${noun}`
        : `Showing ${shown} of ${items.length}`;
      if (empty) empty.hidden = shown > 0;
    };

    chips.forEach((chip) => chip.addEventListener('click', () => {
      chosen = chip.dataset.statusFilter;
      apply();
    }));
    input.addEventListener('input', apply);
    filter.hidden = false;
    apply();
  }

  // ---------- Roadmap ----------
  // A link to a task, such as one from a feature's card, opens the
  // milestone it is in, which is otherwise closed, and shows it.
  const reveal = () => {
    const id = decodeURIComponent(location.hash.slice(1));
    const target = id && document.getElementById(id);
    const details = target && target.closest('details');
    if (!details || details.open) return;
    details.open = true;
    target.scrollIntoView({ block: 'center' });
  };
  if (document.querySelector('.nadir-stages')) {
    window.addEventListener('hashchange', reveal);
    reveal();
  }
})();

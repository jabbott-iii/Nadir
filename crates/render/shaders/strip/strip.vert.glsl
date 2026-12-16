#version 330 core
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

// One strip's vertices, or several joined by vertices that make triangles
// of no area, as a triangle strip. The attributes follow
// `STRIP_VERTEX_FLOATS` in `src/strip.rs`; the parity test checks them.
layout(location = 0) in vec2 position;
// u along the strip, and v across it: 0 on its left, 1 on its right.
layout(location = 1) in vec2 along;
// The texture's region, u0, v0, u1, v1, the same at every vertex of a strip.
layout(location = 2) in vec4 uv_rect;
layout(location = 3) in vec4 color;
// 1 when the region repeats along u, 0 when it stretches.
layout(location = 4) in float repeat;

// The pass's units to clip space: clip = position * view.xy + view.zw.
layout(std140) uniform Camera {
    vec4 view;
};

out vec2 v_along;
flat out vec4 v_uv_rect;
out vec4 v_color;
flat out float v_repeat;

void main() {
    gl_Position = vec4(position * view.xy + view.zw, 0.0, 1.0);
    v_along = along;
    v_uv_rect = uv_rect;
    v_color = color;
    v_repeat = repeat;
}

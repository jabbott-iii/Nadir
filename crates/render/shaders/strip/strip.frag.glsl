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

// Straight alpha, for BlendMode::Alpha and BlendMode::Additive: the texel
// times the tint, which arrives linear (ADR-0013). The renderer builds the
// multiply pipeline from this source with NADIR_MULTIPLY defined, for
// BlendMode::Multiply, which multiplies what is there by the color and
// ignores its alpha: the color is mixed toward white by its alpha first, so
// that a transparent texel leaves what is there as it is (ADR-0118).
uniform sampler2D strip_texture;

in vec2 v_along;
flat in vec4 v_uv_rect;
in vec4 v_color;
flat in float v_repeat;
out vec4 out_color;

void main() {
    // Along the region once, or again each 1 of u; across it once.
    float u = v_repeat > 0.5 ? fract(v_along.x) : clamp(v_along.x, 0.0, 1.0);
    vec2 uv = mix(v_uv_rect.xy, v_uv_rect.zw, vec2(u, clamp(v_along.y, 0.0, 1.0)));
    // No nearer the region's edges than the middle of their texels, so that
    // its neighbors in an atlas never show.
    vec2 half_texel = 0.5 / vec2(textureSize(strip_texture, 0));
    vec2 low = min(v_uv_rect.xy, v_uv_rect.zw) + half_texel;
    vec2 high = max(v_uv_rect.xy, v_uv_rect.zw) - half_texel;
    uv = min(max(uv, low), high);
    vec4 color = texture(strip_texture, uv) * v_color;
#ifdef NADIR_MULTIPLY
    color.rgb = mix(vec3(1.0), color.rgb, color.a);
#endif
    out_color = color;
}

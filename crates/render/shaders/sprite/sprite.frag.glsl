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
uniform sampler2D sprite_texture;

in vec2 v_uv;
in vec4 v_color;
out vec4 out_color;

void main() {
    vec4 color = texture(sprite_texture, v_uv) * v_color;
#ifdef NADIR_MULTIPLY
    color.rgb = mix(vec3(1.0), color.rgb, color.a);
#endif
    out_color = color;
}

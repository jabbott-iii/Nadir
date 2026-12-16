#!/usr/bin/env python3
# Copyright 2026 Joseph Anthony Abbott III
#
# Licensed under the Apache License, Version 2.0 (the "License");
# you may not use this file except in compliance with the License.
# You may obtain a copy of the License at
#
#     http://www.apache.org/licenses/LICENSE-2.0
#
# Unless required by applicable law or agreed to in writing, software
# distributed under the License is distributed on an "AS IS" BASIS,
# WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
# See the License for the specific language governing permissions and
# limitations under the License.

"""Fleet's sounds, made from arithmetic alone.

    python3 games/fleet/make_sounds.py [ASSETS]

writes, into ASSETS (`games/fleet/assets/` if none is given), mono 16-bit
WAVs at 48 kHz, the rate the cook cooks to, so that it keeps them sample for
sample:

  audio/sfx/shot.wav   a turret's shot: a square wave falling from 1,400 Hz
                       to 500 Hz, 90 ms
  audio/sfx/hit.wav    a shot meeting a hull: a thump at 180 Hz under a
                       burst of noise, 120 ms
  audio/sfx/boom.wav   a ship breaking up: low noise and a 55 Hz rumble that
                       die away, 700 ms

Each starts and ends at 0. The WAVs are committed, as the game's other
sources are: this script is how they were made, run by hand to remake them,
never by a build. Its noise comes from a linear congruential generator of
its own, seeded, so it writes the same bytes each time; another machine's
sines may round otherwise in their last bit.
"""
import math
import os
import struct
import sys

RATE = 48_000
TAU = 2 * math.pi


def chunk(kind, data):
    """A chunk, with the pad byte an odd length needs."""
    return kind + struct.pack("<I", len(data)) + data + (b"\0" if len(data) % 2 else b"")


def wav(samples):
    """A WAV of `samples`, 16-bit mono at RATE."""
    fmt = struct.pack("<HHIIHH", 1, 1, RATE, RATE * 2, 2, 16)
    body = b"WAVE" + chunk(b"fmt ", fmt) + chunk(b"data", struct.pack(f"<{len(samples)}h", *samples))
    return b"RIFF" + struct.pack("<I", len(body)) + body


def to_i16(signal, gain):
    """`signal` times `gain` of full scale, as 16-bit samples."""
    return [max(-32768, min(32767, round(x * gain * 32768))) for x in signal]


def noise(count, seed):
    """`count` samples of white noise from -1 to 1, from a linear
    congruential generator (Numerical Recipes' constants) seeded by
    `seed`."""
    state = seed
    out = []
    for _ in range(count):
        state = (1664525 * state + 1013904223) % 2**32
        out.append(state / 2**31 - 1)
    return out


def low_pass(signal, cutoff):
    """`signal` through a one-pole low-pass filter at `cutoff` Hz."""
    k = 1 - math.exp(-TAU * cutoff / RATE)
    out, y = [], 0.0
    for x in signal:
        y += k * (x - y)
        out.append(y)
    return out


def envelope(count, attack, decay):
    """A gain for each of `count` samples: rising over `attack` seconds,
    falling as exp(-t / `decay`), and fading to 0 over the last 5 ms."""
    fade = round(0.005 * RATE)
    gains = []
    for n in range(count):
        t = n / RATE
        rise = min(1.0, t / attack) if attack > 0 else 1.0
        tail = min(1.0, (count - 1 - n) / fade)
        gains.append(rise * math.exp(-t / decay) * tail)
    return gains


def shot():
    """A square wave falling from 1,400 Hz to 500 Hz over 90 ms."""
    count = round(0.09 * RATE)
    phase, square = 0.0, []
    for n in range(count):
        hz = 500 + 900 * math.exp(-n / RATE / 0.03)
        phase = (phase + hz / RATE) % 1.0
        square.append(1.0 if phase < 0.5 else -1.0)
    gains = envelope(count, 0.002, 0.04)
    return [x * gain for x, gain in zip(low_pass(square, 6000), gains)]


def hit():
    """A thump at 180 Hz under a burst of noise filtered below 3 kHz."""
    count = round(0.12 * RATE)
    burst = low_pass(noise(count, 7), 3000)
    gains = envelope(count, 0.001, 0.03)
    return [(0.6 * math.sin(TAU * 180 * n / RATE) + 1.2 * burst[n]) * gain
            for n, gain in enumerate(gains)]


def boom():
    """Noise filtered below 700 Hz and a 55 Hz rumble, dying away over
    700 ms."""
    count = round(0.7 * RATE)
    rumble = low_pass(noise(count, 11), 700)
    gains = envelope(count, 0.004, 0.2)
    return [(2.5 * rumble[n] + 0.5 * math.sin(TAU * 55 * n / RATE)) * gain
            for n, gain in enumerate(gains)]


def main():
    here = os.path.dirname(os.path.abspath(__file__))
    root = sys.argv[1] if len(sys.argv) > 1 else os.path.join(here, "assets")
    folder = os.path.join(root, "audio", "sfx")
    os.makedirs(folder, exist_ok=True)
    for name, signal, gain in [("shot", shot(), 0.35), ("hit", hit(), 0.5), ("boom", boom(), 0.6)]:
        peak = max(abs(x) for x in signal)
        samples = to_i16(signal, gain / peak)
        with open(os.path.join(folder, f"{name}.wav"), "wb") as out:
            out.write(wav(samples))
        sys.stdout.write(f"{name}.wav: {len(samples)} samples, peak {max(map(abs, samples))}, "
                         f"first {samples[0]}, last {samples[-1]}\n")


if __name__ == "__main__":
    main()

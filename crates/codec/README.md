# nadir-codec

Decoders and encoders for the file formats of the Nadir engine: the formats
artists export, which the cook reads, and the small formats of Nadir's own
that the cook writes for the game.

It is part of [Nadir](https://github.com/jabbott-iii/Nadir), a 2D engine for
top-down games on Windows, macOS and Linux, written in Rust with no
third-party crates. Games do not use it directly: the engine's asset types
call its decoders when they load a file, and the cook, `nadir-cook`, reads
its sources and writes its outputs with it.
[nadir_engine](https://crates.io/crates/nadir_engine) does not re-export it;
depend on it directly to read or write these formats on their own.

## Status

Version 0.5: the API will change before 1.0.

Formats made for the game, which reads them at run time:

- **QOI** images (specification 1.0), decoded and encoded: the game's
  textures.
- **KBJ**, Nadir's binary form of a JSON value tree, decoded and encoded:
  cooked data.
- **The cook's atlas file**, which says where each sprite's frames are on
  the atlas pages, which clips they make, and the sprites' named points and
  shapes.
- **The cook's font file**, a bitmap font's metrics, its glyphs by
  character as frames of a sprite of the atlas, and its kerning: the cook
  reads back each one it writes, and nadir-render's `Font` asset reads it
  (roadmap M7.1).
- **The level file and the prefab file**, which nadir-scene loads as
  assets (`Level`, and prefabs through `PrefabLibrary::load`), and the
  engine's `load_level` loads into the world.
- **The particle emitter file**, `data/particles/<name>.kbj`: how an
  emitter makes its particles and how they move and look over their
  lives. The cook checks each one, and nadir-render's particle pools run
  on it.
- **The UI style file**, `data/ui/<name>.kbj`: the font, frames, sizes and
  colors of a game's UI. The cook checks each one, and the engine's
  `UiTheme` asset makes the game UI toolkit's style of it.
- **The pack file**, `game.kpak`: its header and table of contents read
  and checked, an entry found by its path, and its bytes checked against
  their CRC-32 and decompressed. The cook writes it, and nadir-assets'
  `PackSource` reads it.
- **KLZ**, Nadir's LZ77 block compression, for the pack's entries.
- **QOA** sounds, encoded and decoded, whole or a frame at a time into a
  buffer of your own: 16-bit audio at 3.2 bits a sample, for music and long
  sounds. The cook writes them.
- **The sound file**, `.kpcm`: 16-bit samples of 1 or 2 channels as they
  are, for short sounds, decoded and encoded. The cook writes it.
- **The save file**, `.ksav`, decoded and encoded (`ksav`): a 24-byte
  header with a CRC-32 over the whole file, then the save as KBJ.
  nadir-scene's saves read and write it.
- **A resampler** (`pcm`), a windowed sinc that gives the same bits on every
  system and keeps a looped sound's seam: the cook resamples sounds to 48
  kHz with it, and nadir-audio's `Sound` converts a sound cooked at another
  rate that ends in quiet, its last 2 ms within −48 dBFS, to 48 kHz with it
  as it loads.

Formats only the cook reads:

- **PNG**, every color type and bit depth, behind the `png` feature.
- **zlib and DEFLATE** streams (inflate), and the **Adler-32** checksum,
  which PNG's image data needs.
- **Aseprite** sprite sheet data (`--format json-array`), its tags expanded
  into clips, and its slices, named boxes that may move from frame to frame.
- **BMFont** fonts, in the text format.
- **CSV** tables (RFC 4180), as a spreadsheet exports them: a header that
  names the columns, and rows of text cells, each row with the line it
  starts on. The cook checks them by their schemas and writes them as KBJ.
- **LDtk 1.5.3** projects and level files, which the cook reads. Their
  levels are written back with edits too (`ldtk::Writer`), for the
  studio's level editor (roadmap M12.3): only the text of what was
  edited changes, so LDtk's layout and every other member stay as read.
- **WAV** sounds (PCM of 16 and 24 bits, float of 32, mono or stereo),
  which the cook cooks to the sound file or QOA.

Between Nadir's own tools:

- **The cook's report**, the lines that `nadir-cook --report` writes, one
  JSON object a line: each run's jobs, with their state and the source
  files they read, the files not cooked, the warnings and a failure. The
  cook writes it, and the studio reads it (roadmap M12.9), so the reader
  checks each line, its paths included, as untrusted input.
- **The diagnostics channel** (`diagnostics`), one JSON object a line both
  ways: a game run as a demo writes its log, the faults its checks find,
  and its metrics each second, and the studio writes back which checks
  to run and which records to send. Each side reads the other's lines as
  untrusted input. The engine's `diagnostics` feature writes the game's
  side (roadmap M12.4), and Nadir's studio reads it and writes its own
  (M12.5, not yet run by hand on Windows and macOS).

**JSON** (RFC 8259) with the JSONC extensions, comments and trailing
commas, is read and written: the cook reads its data files and sidecars
with it, and KBJ holds the same value tree.

Every decoder takes its input as untrusted. It takes a `Limits`, checks
each size against it before it allocates, returns a `CodecError` for
anything malformed, and never panics, whatever the bytes. JSON, KBJ and
CSV also count the memory of the values they build against its
`max_decoded_bytes`, so a small file cannot decode to a large tree. Each
has a fuzz target in the Nadir repository. QOA's `header` and `decode_frame`, which
allocate nothing, take no `Limits`; its `decode` does.

## Usage

```toml
[dependencies]
nadir-codec = "0.5"
```

Read JSONC text, then store the same value as KBJ and read it back:

```rust
use nadir_codec::json::{self, Value};
use nadir_codec::{CodecError, Limits, kbj};

fn main() -> Result<(), CodecError> {
    let text = r#"{
        // The player's starting stats.
        "name": "hero",
        "hp": 12,
        "speed": 1.5,
    }"#;
    let value = json::parse(text, Limits::default())?;
    assert_eq!(value.get("hp").and_then(Value::as_i64), Some(12));

    let bytes = kbj::encode(&value, Limits::default())?;
    assert_eq!(kbj::decode(&bytes, Limits::default())?, value);
    Ok(())
}
```

Encode a QOI image and decode it again:

```rust
use nadir_codec::qoi::{self, Channels, ColorSpace, Header};
use nadir_codec::{CodecError, Limits};

fn main() -> Result<(), CodecError> {
    let header = Header {
        width: 2,
        height: 1,
        channels: Channels::Rgba,
        color_space: ColorSpace::Srgb,
    };
    // RGBA8, 4 bytes a pixel, rows from the top.
    let pixels = [255, 0, 0, 255, 0, 0, 255, 128];
    let file = qoi::encode(&header, &pixels)?;
    let image = qoi::decode(&file, Limits::default())?;
    assert_eq!(image.pixels, pixels);
    Ok(())
}
```

A file that is not right is an error that says where: a byte offset for a
binary format, a line and column for text, and a member path, such as
`sprites[2].frames[0].w`, for a file checked after it is decoded.

## Features

- `png`: the PNG decoder, `nadir_codec::png`, which only the cook needs. It
  is off by default, so a game that does not ask for it does not build it.
  With it on, `CodecError` has a `Png` variant too.

## Documentation

- API reference: https://docs.rs/nadir-codec
- Design: https://github.com/jabbott-iii/Nadir/blob/main/docs/subsystems/assets-and-codecs.md
- The engine: https://github.com/jabbott-iii/Nadir

## License

Apache License 2.0: see [LICENSE](LICENSE) and [NOTICE](NOTICE).

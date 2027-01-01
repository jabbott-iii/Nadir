# Subsystem: `nadir-codec`, `nadir-assets`, `nadir-cook`

## Design in one paragraph

Authoring formats (PNG, Aseprite JSON, LDtk JSON, WAV, BMFont, CSV) are parsed
**only by the cook tool**. The cook tool turns them into a few simple
runtime formats that we specify and own:

- QOI for textures
- QOA or PCM for audio
- KBJ (binary JSON) for data
- our own level and font formats
- a `.kpak` archive with optional KLZ compression

The shipped game therefore contains only small, fuzzable parsers, while
artists keep their normal tools (ADR-0008, ADR-0012).

## `nadir-codec`

Every decoder:

- takes `&[u8]`, or `&str` for a text format, plus a `Limits` struct
  (`qoa::header` and `qoa::decode_frame`, which allocate nothing, take
  none; `qoa::decode` does)
- returns `Result<_, CodecError>` and **never panics** on any input
- checks every length and offset against the input size before use
- checks every allocation size against `Limits` before allocating

| Module | Spec | Encode | Decode | Shipped in game? | Notes |
| :- | :- | :- | :- | :- | :- |
| `adler32` | RFC 1950 | ✓ | ✓ | no | zlib trailer: `adler32::checksum` |
| `inflate` | RFC 1950/1951 | — | ✓ | no (cook only) | Stored, fixed and dynamic Huffman blocks; output cap from `Limits`. See below |
| `png` (feature `png`) | PNG 1.2 / ISO 15948 | — | ✓ | no | See subset below |
| `qoi` | qoiformat.org spec | ✓ | ✓ | yes | Textures, golden references |
| `qoa` | qoaformat.org spec | ✓ | ✓ | yes | Music and long SFX; LMS predictor, 20-sample slices; a frame at a time, for music as it plays. See subset below |
| `wav` | RIFF/WAVE | — | ✓ | no | PCM 16/24-bit int, 32-bit float; mono/stereo. See subset below |
| `kpcm` | The sound file, version 1, below | ✓ | ✓ | yes | 16-bit samples of 1 or 2 channels as they are, for short sounds (M6.6, ADR-0049). See below |
| `pcm` | Below | — | — | yes (a sound's conversion as it loads, M6.7) | `resample`, a windowed sinc the same bits on every system, and `to_i16`. See below |
| `klz` | Below | ✓ | ✓ | yes | Pack entry compression. See below |
| `json` | RFC 8259 + JSONC (`//`, `/* */`, trailing commas) | ✓ | ✓ | yes (a prefab's source JSON, development data, the settings file) | Order-preserving objects: `Vec<(String, Value)>` |
| `kbj` | Below | ✓ | ✓ | yes | Binary form of the JSON value tree for cooked data. See below |
| `bmfont` | AngelCode BMFont text format | — | ✓ | no | `info`, `common`, `page`, `char`, `kerning` lines. See subset below |
| `csv` | RFC 4180, in UTF-8 | — | ✓ | no (cook only) | A header that names the columns, then rows of text cells (M17.1). See subset below |
| `aseprite` | Aseprite's `--format json-array` sprite sheet data | — | ✓ | no (cook only) | Frames, sheet, tags expanded to clips (ADR-0035), slices (M17.3, ADR-0135). See subset below |
| `atlas` | The cook's atlas file, version 3, below | — | ✓ | yes | KBJ, then checked strictly; read by render's `Atlas` asset (ADR-0033, ADR-0035, ADR-0135). See below |
| `font` | The cook's font file, version 1, below | — | ✓ | yes | KBJ, then checked strictly; the cook reads back what it writes (M7.1, ADR-0053), and render's `Font` asset reads it (M7.2, ADR-0054). See below |
| `ldtk` | LDtk 1.5.3's project `.ldtk` and level `.ldtkl` JSON | ✓ | ✓ | no (cook only; the studio writes) | The members the cook uses, checked against the project's definitions (ADR-0038). `Writer` writes a level back with its edits, into the text as read (M12.5, ADR-0111). See subset and writer below |
| `level` | The cook's level file, version 2, below | — | ✓ | yes | KBJ, then checked strictly (ADR-0038). See below |
| `prefab` | The prefab file, below | — | ✓ | yes | KBJ, or its source's JSON, then checked strictly (ADR-0038). See below |
| `emitter` | The particle emitter file, below | — | ✓ | yes | KBJ, or its source's JSON, then checked strictly (M14.2, ADR-0122). See "Emitter file reader" |
| `ui_style` | The UI style file, below | — | ✓ | yes | KBJ, or its source's JSON, then checked strictly (M15.4, ADR-0131). See "UI style file reader" |
| `kpak` | The pack file, version 1, below | — | ✓ | yes | Header, TOC and string table checked strictly; each entry's CRC before its KLZ (ADR-0041). See below |
| `ksav` | The save file, version 1, below | ✓ | ✓ | yes | A 24-byte header with a CRC-32 over the whole file, then a KBJ payload, checked strictly (M9.4, ADR-0068). See "Save file reader and writer" |
| `settings` | The settings file, version 1, below | ✓ | ✓ | yes | JSONC, read leniently: each setting falls back to the game's default alone, and members it does not know are kept when it is written (M9.3, ADR-0077). See "Settings file reader and writer" |

### Inflate (documented, tested)

`inflate::zlib(&[u8], Limits)` decompresses a zlib stream (RFC 1950), and
`inflate::raw(&[u8], Limits)` a bare DEFLATE stream (RFC 1951), each into a
new `Vec`. The PNG decoder uses the same code.

- **Accepted:** the streams zlib 1.3 decodes to their end given its largest
  window, and nothing else. As zlib does, it rejects a set of code lengths
  that is over-subscribed, or incomplete unless it is one code of one bit
  (a code-length code may never be incomplete; a distance code may have no
  codes at all, for a block of literals only); a literal/length code
  without the end of block; more than 286 literal/length or 30 distance
  codes; symbols 286 and 287 and distances 30 and 31; a distance before the
  start of the output; a preset dictionary. It decodes length code 284 with
  extra bits 31 as 258, as zlib does. The zlib header's method, window size
  (at most 32 KiB) and check bits, and the Adler-32 at the end, are
  checked.
- **Rejected, although zlib accepts it:** bytes after the end of the stream
  (zlib leaves them unread), and output past `max_decoded_bytes`.
- **Not checked, as by zlib given its largest window:** that every distance
  fits the window the zlib header declares. libpng asks zlib for the
  header's window instead, and rejects a PNG whose image data reaches
  further back.
- **Limits:** the output, at most `max_decoded_bytes`. It grows by doubling,
  clamped to the limit, so no allocation passes it.
- **Errors:** `CodecError::Inflate { offset, kind }`, with the offset of the
  byte that holds the first bit of the item at fault: a block header, a
  code, its extra bits, the zlib header or the Adler-32. A problem with a
  dynamic block's code lengths (too many codes, over-subscribed,
  incomplete, no end of block) is placed at the block's header.
  `UnexpectedEnd` is placed at the end of the input, and says what should
  have come next.
- **Vectors:** hand-assembled streams in the unit tests of
  `crates/codec/src/inflate.rs`, among them every length and distance code
  at its edges, the farthest match (258 bytes from 32,768 back), and the
  code shapes zlib accepts but never writes; property tests in
  `crates/codec/tests/inflate.rs`, whose encoder writes stored, fixed and
  dynamic blocks with codes of up to 15 bits.
- **Fuzz target:** `inflate`, with seeds in `fuzz/corpus/inflate/`: streams
  zlib made, streams the property tests' encoder made with shapes zlib
  never writes, and one hand-assembled match from 32,768 back. It decodes each input as a zlib stream, and after its two
  header bytes as a bare one, with a limit of 1 MiB so that `TooMuchOutput`
  is reachable. It also checks the answers: a zlib stream that decodes holds
  a bare stream that decodes to the same bytes, and decodes with a limit of
  exactly its length but not one less.

### PNG subset (documented, tested)

`png::decode(&[u8], Limits)` reads a PNG file into an `Image`: its width,
height and RGBA8 pixels, rows from the top, alpha straight, and the names
of the chunks it ignored that the cook tool should warn about.

- **Supported** (ADR-0027):
  - every color type and bit depth: grayscale at 1, 2, 4, 8 and 16 bits;
    RGB, grayscale with alpha and RGBA at 8 and 16; palettes at 1, 2, 4
    and 8
  - bit depth 16, down-converted to the nearest 8-bit value,
    `round(v / 257)`; libpng's `png_set_strip_16` truncates instead
  - grayscale below 8 bits, scaled to 0–255
  - `tRNS`, compared at the image's own bit depth (16-bit samples before
    they are rounded)
  - Adam7 interlacing; a pass with no columns or no rows has no rows at
    all, not even filter bytes
  - all five filter types
  - every chunk's CRC, and the image data's Adler-32, verified
- **Ignored, and named in `Image::ignored`:** the chunks that say how the
  colors are encoded, `gAMA`, `cHRM`, `sRGB`, `iCCP`, `cICP`, `mDCV` and
  `cLLI`, and the text chunks `tEXt`, `zTXt` and `iTXt`; each once, in the
  order first met. We assume sRGB. The decoder logs nothing: the cook tool
  warns once for a file that names a color chunk other than `sRGB`
  (ADR-0031). Other ancillary chunks are ignored without a word.
- **Rejected with a clear error:** unknown critical chunks (Apple's `CgBI`
  among them: it comes before `IHDR`, so the error is that the first chunk
  is not `IHDR`), APNG animation chunks (`acTL`, `fcTL`, `fdAT`).
- **Rejected, although libpng 1.6 loads it**, with a warning or none
  (each measured through GdkPixbuf; a file this damaged is better exported
  again than cooked):
  - a CRC that does not match in an ancillary chunk
  - bytes after `IEND`, or `IEND` with data
  - bytes after the image data's zlib stream, or image data that inflates
    to more than the image needs
  - an `IDAT` after another chunk once the image data has ended, empty or
    not
  - a palette index past the end of the palette (libpng draws it black)
  - `PLTE` in a grayscale image, after `IDAT`, or after `tRNS`; a suggested
    `PLTE` in an RGB or RGBA image of a length no palette has
  - `tRNS` in an image with alpha, after `IDAT`, a second time, before the
    palette, of a length a gray or RGB value does not have, or with more
    alphas than the palette has entries that the bit depth can index
- **Accepted, as libpng accepts it** (silently for the first, with a
  warning for the other two):
  - a palette longer than the bit depth can index, whose extra entries no
    pixel can use (Go's image/png rejects it)
  - a palette `tRNS` with no alphas, as if there were none
  - a gray or RGB `tRNS` value past the bit depth, read in the bits the
    depth has: in an 8-bit image, 0x0100 makes 0x00 transparent. Go's image/png reads the low byte at 8 bits, but does not
    mask the value at gray 1, 2 and 4 bits.
- **Accepted, although libpng rejects it:** image data that reaches further
  back than the window its zlib header declares (see Inflate above).
- **Limits:** width and height each at most `max_texture_dimension` (and
  PNG's own 2³¹ − 1 whatever the limits say), and `width × height × 4` at
  most `max_decoded_bytes`. Decoding holds the inflated image data beside
  the pixels, and it may pass the limit: at most 2.25 times the pixels'
  bytes (16-bit RGBA one pixel wide, 9 bytes a row for 4). With the image
  data split over several `IDAT` chunks, it also holds a copy of the
  compressed data. Before it allocates, the decoder checks the claimed size against the
  input: DEFLATE gives at most 1,032 bytes a byte, so image data shorter
  than `needed / 1032` is `TooLittleImageData`. The cook tool decodes
  source sheets wider than a texture with a raised `max_texture_dimension`
  (M5.4).
- **Errors:** `CodecError::Png { offset, kind }`, with the byte offset of
  the problem in the file. A problem inside the image data is placed at its
  byte, in whichever `IDAT` chunk holds it; one found after inflating (a
  filter type, a palette index) at the first `IDAT` chunk.
- **Vectors:** `crates/codec/tests/png/`: 109 small images, each with the
  pixels it decodes to (`.rgba`), made by `make_vectors.py` there, which
  shares no code with the decoder. They cover every color type and bit
  depth with and without interlacing, each filter on first rows, sizes that
  leave Adam7 passes empty, transparency and its edge cases, padding bits
  set, split and stored image data, and ancillary chunks. libpng decodes
  them to the same pixels, but truncates 16-bit samples. Go's image/png
  gives the same pixels too, but for the two cases above: it does not mask
  the `tRNS` of `g2n_trns_masked`, and rejects the long palette of
  `p2n_pal256`. Error cases are in the
  unit tests of `crates/codec/src/png.rs`; property tests in
  `crates/codec/tests/png.rs`.
- **Fuzz target:** `png`, with seeds in `fuzz/corpus/png/` (a selection of
  the vectors). It decodes to 16 MiB of pixels at most (2048 × 2048 RGBA),
  so that a valid input of the fuzzer's 64 KiB that inflates to a large
  image takes a third of a second, not the seconds it would with the
  game's limit (ADR-0028). It decodes each input, then a repaired copy, so
  that mutations get past the checksums: the signature restored; the first
  chunk taken as `IHDR` of 13 bytes; the chunks after an insertion or a
  deletion found again by their types; a length past the end cut at the
  next chunk; the walk ended at the first `IEND`, which is emptied, or
  added; every CRC and the Adler-32 rewritten (when the image data inflates
  to 1 MiB or less); the `IDAT` chunks kept as they were. When that copy's
  image data is the wrong size for its header, it also decodes one with the
  image data re-packed to the size the header needs; when bytes follow the
  zlib stream, one with them cut. Of 20,000 inputs mutated from the seeds,
  2 reach the image data as they are; repaired, 9,370 do, and 4,141 reach
  the filters.

### KLZ block format (our own, LZ77, byte-oriented; documented, tested)

`klz::decompress(&[u8], raw_size, Limits)` decodes a stream into exactly
`raw_size` bytes, which the caller knows (a pack's table of contents holds
it). `klz::compress(&[u8])` writes one.

```
stream := block*            ; until input exhausted
block  := token:u8
          [extra literal length: 255-run bytes + final byte]  if token>>4 == 15
          literals[lit_len]
          offset:u16 LE                                       (absent on last block)
          [extra match length: 255-run bytes + final byte]    if token&15 == 15
lit_len   = (token >> 4) + extras
match_len = (token & 15) + 4 + extras
```

- **The last block** holds literals only, maybe none: the input ends right
  after its literals, and its token's match half is 0. Every stream but the
  empty one ends with one. The empty stream, no bytes at all, decodes to no
  bytes.
- **A match** copies `match_len` bytes from `offset` back, and may overlap
  what it writes (offset 1 repeats the last byte).
- **Rejected:** offset 0; an offset past the bytes produced so far; a
  stream that ends after a match, or inside a block; a last block whose
  token has a match half; output longer or shorter than `raw_size`; extra
  length bytes that add up past what a `usize` counts.
- **Limits:** `raw_size` at most `max_decoded_bytes`. Before it allocates,
  the decoder also checks `raw_size` against the stream: a block with `k`
  extra match length bytes gives at most `255k + 18` bytes from `k + 3`,
  so no stream gives 255 bytes a byte, and `raw_size > 255 × len` is cut
  short (`UnexpectedEnd` at the end of the stream).
- **Errors:** `CodecError::Klz { offset, kind }`, with the byte offset of
  the item at fault: the token for a last block with a match half, the
  match's offset for a bad offset or a match past `raw_size`, the literals
  for literals past it, and a length's first extra byte for one too large
  to count. `TooShort` and `UnexpectedEnd` are placed at the end of the
  stream (`UnexpectedEnd` says what should have come next), and
  `TooManyBytes` at 0.
- **The encoder** is greedy. A table of 2^16 positions is indexed by the
  top 16 bits of the next 4 bytes, read as a little-endian `u32`, times
  2,654,435,761 (mod 2^32). At each position it looks up the last position
  with the same index and stores its own; it takes the candidate when it is
  at most 65,535 bytes back and its 4 bytes are the same, extends the match
  as far as the bytes agree, and goes on after it, storing no positions
  inside it. It ends with a block of the literals left. Incompressible data
  grows by at most `n / 255 + 2` bytes.
- **Encoder output is not part of the format.** Any stream the grammar
  allows is valid, whoever wrote it. Changing the encoder changes what the
  cook writes, and the vectors' encoder streams, but not the format, so it
  needs no format version.
- **Vectors:** `crates/codec/tests/klz/`, made by `make_vectors.py` there,
  which has its own decoder and its own port of the encoder: 30 streams
  with the bytes they give. Hand-assembled ones cover literal and match
  lengths at the edges of their 4-bit parts and extra bytes, runs at offset
  1, the farthest offset, an empty last block, and the most 6 bytes can
  give (274). The encoder's streams, which `klz::compress` must write byte
  for byte, cover runs, text, noise, repeats too far apart to match, and a
  repeat exactly 65,535 back, which it must use, beside one 65,536 back,
  which it must not. Error cases are in the unit tests of
  `crates/codec/src/klz.rs`; property tests in `crates/codec/tests/klz.rs`
  (round trips, a 1 MiB run, the growth bound, every stream cut short,
  wrong sizes, damage).
- **Fuzz target:** `klz`, with seeds in `fuzz/corpus/klz/`, each a 4-byte
  size and a stream (`.klzs`). The size, little-endian and modulo
  1 MiB + 1, is the size the stream must give, with a limit of 1 MiB. A
  stream that ends short of its size must then decode at the size it
  reached, and the input itself, compressed, must decompress to itself.

### JSON and JSONC subset (documented, tested)

`json::parse(&str, Limits)` reads RFC 8259 JSON plus the JSONC extensions
into a `Value` tree. It takes `&str` rather than bytes because JSON is text.
`to_string_compact` and `to_string_pretty` write strict RFC 8259 JSON.

```rust
pub enum Value {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    String(String),
    Array(Vec<Value>),
    Object(Vec<(String, Value)>),   // members in document order
}
```

- **Accepted beyond RFC 8259:**
  - `//` and `/* */` comments wherever whitespace is allowed; block comments
    do not nest
  - one trailing comma after the last entry of an array or object
  - a leading byte-order mark
- **Numbers:**
  - Written as an integer and fits `i64`: `Int`.
  - Anything else: `Float`. That includes a fraction or exponent, an integer
    too large for `i64`, and `-0`.
  - Too large for `f64`: an error.
  - The writers always give a float a `.` or an exponent, so `Int` and
    `Float` survive a round trip. KBJ relies on that distinction.
  - NaN and the infinities cannot be written as JSON; the writers emit
    `null` for them.
- **Rejected, although some parsers allow it:**
  - the same key twice in one object
  - a `\uXXXX` escape that is half of a surrogate pair
  - raw control characters in strings, including tabs and newlines
  - leading zeros, a leading `+`, hex numbers, `NaN`, `Infinity`
  - single quotes and unquoted keys
- **Limits** (see the table below): nesting depth, string length in decoded
  bytes (keys included), entries per array or object, and the bytes of the
  values built, counted against `max_decoded_bytes` as each value starts
  (ADR-0100). A document of only scalars has depth 0. Exceeding a limit is
  an error.
- **Errors:** `CodecError::Json { line, column, kind }`. Lines and columns
  start at 1, and columns count characters, not bytes.
- **Not preserved:** comments and layout are lost when a document is parsed
  and written back. Member order is kept.
- **Where each value is:** `parse_spans`, inside the crate, parses as
  `parse` does and also returns each value's byte range in the text, and
  its items' or members' ranges, for the LDtk writer, which replaces the
  text of a value and keeps the rest (M12.5, ADR-0111). It accepts
  exactly what `parse` accepts: the ranges are not counted against
  `max_decoded_bytes`.
- **Vectors:** `crates/codec/tests/json/`.
- **Fuzz target:** `json`, with seeds in `fuzz/corpus/json/`.

### QOI subset (documented, tested)

`qoi::decode(&[u8], Limits)` reads a QOI file (specification 1.0) into an
`Image`: its `Header` and its pixels. `qoi::encode(&Header, &[u8])` writes
one, byte for byte as the reference encoder (`qoi.h`) does.

- **Pixels:** always RGBA8, 4 bytes each, rows from the top. The header's
  channel count (3 or 4) and color space (0 sRGB, 1 linear) describe the
  image; they do not change how chunks are read, so an RGB file decodes
  to RGBA with whatever alpha its chunks give (255 unless they change it).
  The encoder refuses an RGB image with an alpha other than 255.
- **Accepted:** every chunk of the specification. The decoder stores each
  pixel in its table after every chunk, runs and lookups included, as the
  reference decoder does.
- **Rejected, although the reference decoder accepts it:**
  - a run that goes past the last pixel
  - chunks that run out before the last pixel, where the reference repeats
    the last pixel decoded: here the end marker is read as chunks, and the
    file is cut short or its end marker is wrong
  - an end marker that is missing or wrong, and any byte after it
- **Rejected, as by the reference:** a magic other than `qoif`, a width or
  height of 0, a channel count other than 3 or 4, a color space other than
  0 or 1.
- **Limits** (see the table below): width and height each at most
  `max_texture_dimension`, and `width × height × 4` at most
  `max_decoded_bytes`. Before it allocates, the decoder also checks the
  claimed size against the input: a chunk byte gives at most 62 pixels, so
  `ceil(pixels / 62) > len − 14` is cut short (`UnexpectedEnd` at the end of
  the input).
- **Errors:** `CodecError::Qoi { offset, kind }`, with the byte offset of
  the problem in the file. `UnexpectedEnd` says what should have come next.
  The encoder's errors are `CodecError::QoiEncode { kind }`.
- **Vectors:** hand-computed in the unit tests of `crates/codec/src/qoi.rs`,
  one or more for each chunk and each edge of its range; property tests in
  `crates/codec/tests/qoi.rs`.
- **Fuzz target:** `qoi`, with seeds in `fuzz/corpus/qoi/`, made by a
  separate port of the reference encoder. A test in `xtask` checks that
  `qoi::encode` writes each one back byte for byte.

### KBJ (binary JSON value tree; documented, tested)

`kbj::encode(&Value, Limits)` writes a JSON `Value` (see above) as a KBJ
file, and `kbj::decode(&[u8], Limits)` reads one back.

```
value := tag:u8 payload
  0x00 null | 0x01 false | 0x02 true
  0x03 i64 (zigzag LEB128) | 0x04 f64 (8 bytes LE)
  0x05 string: len:LEB128 bytes(UTF-8)
  0x06 array:  count:LEB128 value*
  0x07 object: count:LEB128 (key:string-payload value)*
file  := "KBJ1" value
```

- **Numbers:** LEB128 is unsigned, 7 bits a byte, low bits first, at most
  10 bytes for 64 bits; an `i64` is zigzag-encoded first (0, −1, 1, −2, …
  as 0, 1, 2, 3, …). A float is its IEEE 754 bits, so −0.0, subnormals and
  the infinities are kept exactly, unlike in JSON text, where they become
  `null` (ADR-0028).
- **One encoding per value** (ADR-0028): `decode` accepts only the bytes
  `encode` writes. It rejects a LEB128 number with more bytes than it needs
  (a last byte of 0 after the first, `OverlongNumber`, however long) or
  past 64 bits (a 10th byte above 1, or bits in an 11th or later,
  `NumberTooLarge`), any NaN but the quiet NaN
  `0x7ff8_0000_0000_0000`, which `encode` writes for every NaN, the same
  key twice in one object (as the JSON parser does), strings that are not
  UTF-8, unknown tags, and bytes after the value. A magic other than `KBJ`
  is `NotKbj`; a version other than `1` is `UnsupportedVersion`.
- **Limits**, as for JSON: nesting depth (a file of one scalar has depth 0;
  64 levels pass, 65 do not), string length in bytes (keys included),
  entries per array or object, and the bytes of the values built, counted
  against `max_decoded_bytes` ("Limits" below; ADR-0100). Before it
  reserves room for a container, the decoder checks the count against the
  bytes left (an item takes at least 1, a member 2), then counts the
  entries against the budget, and reserves at most 1,024 entries ahead: up
  to 64 containers are open at once, each claiming the same bytes, so
  reserving every claim in full could reserve 64 times the input's worth
  of values.
- **The encoder refuses** what the decoder would, with the same limits:
  the same key twice, nesting, entries, a string or the values' bytes past
  a limit. So every
  file written can be read back, a value survives the round trip (NaN
  payloads aside), and a file decoded and encoded again gives the same
  bytes.
- **Duplicate keys** are found as the JSON parser finds them: as each key
  is read in objects of up to 16 members, by sorting in larger ones, so a
  large object cannot make the check quadratic.
- **Errors:** `CodecError::Kbj { offset, kind }`, with the byte offset of
  the tag, number or string at fault; `UnexpectedEnd` at the end of the
  input, saying what should have come next. The encoder's errors are
  `CodecError::KbjEncode { kind }`.
- **Vectors:** byte strings worked out by hand in the unit tests of
  `crates/codec/src/kbj.rs`, for every tag, LEB128 from one byte to two
  and at ten, zigzag at both ends of `i64`, and each error; property tests
  in `crates/codec/tests/kbj.rs`: random values, compared bit for bit, and
  the JSON test documents survive a round trip; files cut short and damaged
  files.
- **Fuzz target:** `kbj`, with seeds in `fuzz/corpus/kbj/`: the JSON seed
  corpus encoded, and `large_objects.kbj`, whose objects of more than 16
  members let mutations reach the sorted duplicate-key check. Every file
  that decodes must encode back to its own bytes.

### WAV subset (documented, tested)

`wav::decode(&[u8], Limits)` reads a WAV file into a `Wave`: its sample
rate, its channels, how it stored its samples, and the samples as `f32`,
interleaved. The cook turns those below `audio/` into the sound file or
QOA (M6.6; below, "Sounds").

- **Supported:** `WAVE_FORMAT_PCM` at 16 and 24 bits,
  `WAVE_FORMAT_IEEE_FLOAT` at 32 bits, and `WAVE_FORMAT_EXTENSIBLE` with
  either as its subformat, whose valid bits may be anywhere from 1 to all
  the bits its samples hold; mono and stereo. Integer samples are scaled
  to [−1, 1) as libsndfile scales them, by 1/32768 and 1/8388608; float
  samples are kept as they are, past ±1 too.
- **Ignored:** every chunk other than `fmt ` and `data`, the byte rate, the
  extensible format's channel mask, and everything after `data`: so a
  missing pad byte after odd data, as GStreamer and Python's `wave` module
  write it, does not matter. A RIFF size of odd length may be followed by
  its pad byte or not.
- **Rejected:** other sample formats (8-bit, 32-bit integer, 64-bit float,
  compressed ones), with an error that says to export again as one of the
  supported ones: jsfxr, among others, writes 8-bit WAVs unless it is told
  to write 16; more than two channels, or none; a sample rate of 0; RF64
  and BW64; a NaN or infinite float sample; a RIFF size that is not the
  file's; a chunk past the end of the form; a missing `fmt ` or `data`, a
  second `fmt `, or `data` before `fmt `; a `fmt ` too short for its
  format; an extensible subformat that is not PCM or float, or valid bits
  of 0 or more than the samples hold; data that ends inside a frame.
- **Rejected, although libsndfile reads it** (ADR-0028): 8-bit and 32-bit
  integer PCM, PCM of 12 or 20 bits in larger samples, 64-bit float, and
  compressed formats (A-law, µ-law, ADPCM); more than two channels; RF64
  and BW64; a block
  alignment other than the channels times the bytes a sample, which
  libsndfile replaces with its own; a RIFF size that does not match the
  file, as a file written to a pipe or cut short has (the error says so),
  and a chunk past the end; NaN and infinite samples; valid bits of 0, or
  more than the samples hold; data that ends inside a frame. Each is better
  exported again than cooked.
- **Limits:** the samples, at 4 bytes each as `f32`, at most
  `max_decoded_bytes`: with the default, about 11.6 minutes of stereo at
  48 kHz. The cook reads WAVs within 512 MiB, about 23 minutes (M6.6).
- **Errors:** `CodecError::Wav { offset, kind }`, with the byte offset of
  the chunk or field at fault (for an extensible format, the subformat's
  tag or its valid bits), or of the sample for a NaN.
- **Vectors:** `crates/codec/tests/wav/`: 21 files with the samples each
  decodes to (`.f32`), made by `make_vectors.py` there, which writes RIFF
  itself and computes the samples from the ones it wrote. They cover each
  format in mono and stereo, plain and extensible, odd data with and
  without its pad byte, chunks to skip before and after the data, no
  frames, one frame, 8 kHz and 96 kHz, a float `fmt ` of 16 bytes as
  arecord writes it, and 20 valid bits of 24. libsndfile decodes every one
  to the same samples. Of 294 WAV files on the development machine, 288
  decode to the samples libsndfile gives, bit for bit; 5 are 8-bit or
  32-bit integer, and 1 has a wrong block alignment. Error cases are in the
  unit tests of `crates/codec/src/wav.rs`.
- **Fuzz target:** `wav`, with seeds in `fuzz/corpus/wav/` (a selection of
  the vectors).

### QOA subset (documented, tested)

`qoa::encode(&Header, &[i16])` writes a QOA file (qoaformat.org; the
reference is `qoa.h`) of 16-bit samples, interleaved, at 3.2 bits a
sample. `qoa::decode(&[u8], Limits)` reads one back into a `Sound`: its
`Header` (channels, sample rate, samples a channel) and its samples.
`qoa::header(&[u8])` reads and checks the file's header and its first
frame's, and that the bytes are the whole file, and
`qoa::decode_frame(&[u8], &Header, offset, &mut [i16])` decodes one frame, 5120
samples a channel (`FRAME_LEN`) but the last, into the caller's buffer,
allocating nothing: each frame carries its predictors' state, so frames
decode alone and in any order, and the mixer can stream music from the
file in memory (M6.2). `decode` is a `header` and a `decode_frame` for each
frame (ADR-0045).

- **Accepted:** 1 to 8 channels, as the reference's `QOA_MAX_CHANNELS`;
  sample rates of 1 to 16,777,215 Hz; 1 to 2^32 − 1 samples a channel.
- **Rejected, as by the reference:** a magic other than `qoaf`; a header
  of 0 samples, which marks a stream whose length its encoder did not know;
  0 channels or more than 8; a sample rate of 0.
- **Rejected, where the reference gives the samples of the frames before
  the fault, or reads more than the format allows** (ADR-0045): a frame
  whose channels or sample rate are not the first frame's; a frame whose
  samples, size or place is not the one the file's sample count gives it
  (every frame but the last holds 5120 samples a channel, and the last the
  rest, each in exactly the bytes its samples take), where the reference
  also reads a frame larger than its slices and stops at the first short
  frame; a file shorter or longer than its frames; a last slice whose
  unused residuals are not 0, which the reference does not look at and the
  specification says must be.
- **The encoder** searches each slice's scale factor as the reference
  does, from the last slice's on, with its penalty for weights grown large,
  in the same 32-bit arithmetic, which wraps where C's `int` does. Where
  the weights it carries into a frame no longer fit in the 16 bits the
  frame holds, the reference goes on from its own values; this encoder goes
  on from the 16 bits, as the decoder will (ADR-0045). Loud, regular
  signals reach the case: a pattern of period 4 at full scale carries
  weights of 57,865 into its second frame (the vector `wide_weights`); the
  other vectors carry at most 16,388 into a frame (`vectors.txt`). The
  encoder refuses 0 samples, channels or a rate outside the above, and
  samples that are not `samples × channels`.
- **Limits:** the samples, at 2 bytes each, at most `max_decoded_bytes`.
  The header's sample count gives the file's length exactly, and the
  decoder checks it before it allocates, so a file claims at most about 5
  bytes of samples for each of its own.
- **Errors:** `CodecError::Qoa { offset, kind }`, with the byte offset of
  the field or slice at fault; the encoder's are
  `CodecError::QoaEncode { kind }`.
- **Vectors:** `crates/codec/tests/qoa/`: 13 sounds, made by
  `make_vectors.py` there, a port of the reference encoder in Python that
  shares no code with the crate: the samples encoded (`.src`), the file
  (`.qoa`), and the samples its encoder reconstructed as it chose each
  residual (`.i16`), with the largest weight carried into a frame in
  `vectors.txt`. They cover one sample, one slice, short slices in stereo,
  8 channels, the highest sample rate, full-scale extremes, two frames in
  mono and stereo, clipped sines that bring in the search's penalty, a
  second frame whose search starts again, two channels whose searches go
  their own ways, and weights past 16 bits at a frame's start. Each decodes
  to its reconstruction sample for sample, and `qoa::encode` writes each
  byte for byte. Error cases,
  the tables against their formulas, and the predictor are in the unit
  tests of `crates/codec/src/qoa.rs`.
- **Signal-to-noise ratio** (`crates/codec/tests/qoa.rs`), measured on a
  second of each signal and asserted to the dB: a 440 Hz tone at −6 dBFS
  71 dB, a chord in stereo 58 dB, a sweep from 20 Hz to 20 kHz 64 dB, a
  tone at −50 dBFS 39 dB, white noise 16 dB, a square wave 19 dB, and
  plucks of noise 13 dB, each at 3.23 to 3.24 bits a sample.
- **Fuzz target:** `qoa`, with seeds in `fuzz/corpus/qoa/`: the small
  vectors, and three of two frames. A sound it decodes is encoded again
  and decoded, which fuzzes the encoder too. Most mutations change a file's
  length, which the decoder refuses first; the damage tests in
  `crates/codec/tests/qoa.rs` change bytes in place and reach the frames.

### Sound file reader and writer (documented, tested)

`kpcm::encode(&Header, &[i16])` writes the sound file, `.kpcm` (below,
"Sound file"), of 16-bit samples, interleaved; `kpcm::decode(&[u8], Limits)`
reads one back into a `Sound`, its header and its samples. The format is
lossless and canonical: a file that decodes encodes back to its own bytes.
As built in M6.6 (ADR-0049).

- **Accepted:** version 1; 1 or 2 channels, the mixer's; a sample rate of 1
  to 384,000 Hz (`kpcm::MAX_SAMPLE_RATE`, nadir-audio's); 1 frame or more;
  the reserved byte 0; exactly the samples the header gives, and nothing
  after them.
- **The checks run in this order**, and the first that fails is the error:
  the magic, `KPCM`, or as much of it as there is (so a short file of
  another kind is "not a sound file", not "cut short"); the header's 16
  bytes; the version (any other is "not supported"); the channels; the
  reserved byte; the rate; the frames; the samples' bytes, 2 each, against
  `max_decoded_bytes`; the length. Nothing is allocated before.
- **The encoder** refuses, in this order, channels other than 1 or 2, a
  rate of 0 or above 384,000, no frames, and samples that are not frames ×
  channels of them.
- **Errors:** `CodecError::Kpcm { offset, kind }`, with the byte offset of
  the field, or of the input's end where it is cut short, or of the first
  byte after the samples; the encoder's `CodecError::KpcmEncode { kind }`.
- **Vectors:** `crates/codec/tests/kpcm/`: 23 files, made by
  `make_vectors.py` there field by field with Python's `struct`, sharing no
  code with the reader. Six read, each with its samples written apart
  (`.i16`), chosen so that bytes or channels swapped would read otherwise
  (mono, stereo, one frame, the extremes of 16 bits at 384,000 Hz, silence,
  100 frames); the encoder writes each byte for byte. Seventeen each break
  one rule (versions 0 and 2, channels 0 and 3, rates 0 and 384,001, a
  3-byte file that is not one, a QOA header, cut in the header or the
  samples, a byte after them, the limit), with the kind and the offset.
  Every prefix of a good file, and one byte more, is refused; 3,000
  damaged ones are read or refused without a panic, and those read encode
  back to their bytes.
- **Fuzz target:** `kpcm`, with seeds in `fuzz/corpus/kpcm/` (the six good
  vectors): a file it decodes has the samples its header gives, and
  encodes back to its own bytes.

### Resampler (documented, tested)

`pcm::resample(&[f32], channels, from, to, looped, Limits)` changes a
sound's rate; `pcm::resampled_frames` says how many frames it gives;
`pcm::to_i16` makes a 16-bit sample of an `f32` one. As built in M6.6
(ADR-0049), for the cook, and for M6.7's conversion at load.

- **The filter:** a windowed sinc over 32 zero crossings each side, under a
  Kaiser window of β = 9, its −6 dB cutoff at 0.91 of the lower of the two
  rates' Nyquist frequencies, tabulated at 512 points a zero crossing and
  interpolated; each output sample's weights are divided by their sum, so a
  constant stays the constant. Measured, alike at every ratio tried, from
  384,000 Hz to 8,000 and back: a tone up to 0.82 of the lower Nyquist
  frequency keeps its level within 0.00021 dB and stays 92 dB or more below
  the tone itself; 0.84 of it loses 0.015 dB, and 0.86, 0.24 dB; a tone 1%
  above the output's Nyquist frequency is down by 91 dB. Ten seconds of
  mono at 44.1 kHz take about 0.4 s to 48 kHz, optimized.
- **Rates:** 1 to 384,000 Hz (`pcm::MAX_RATE`, the sound file's), falling
  by 48 times at most (`pcm::MAX_FALL`, 384,000 Hz to 8,000), which bounds
  the kernel's reach to 1,688 input frames each side of a point, and
  rising by 48 times at most (`pcm::MAX_RISE`, 8,000 Hz to 384,000), so
  that each input frame makes at most 48 output frames (M11.9,
  ADR-0101): from 1 Hz to 384,000, a second of input would make 384,000.
- **Length and place:** `frames × to / from` frames, rounded to the
  nearest, 1 or more; output frame `n` is at input frame `n × frames /
  output frames`, as a whole number and a remainder, so nothing drifts.
- **Edges:** 0 past either end of a sound; a looped one goes on from its
  other end, so its seam is resampled as any other point, and the loop's
  length is exact (its pitch moves by at most half an output frame over
  the loop): a tone looped in 10,000 frames at 44.1 kHz keeps its seam
  within −100 dB at 48 kHz.
- **Equal rates** give the samples as they are.
- **Determinism:** `f64` with `+ − × ÷`, `sqrt` and `floor` only, which IEEE
  754 fixes and Rust neither fuses nor reorders; `sin(πx)` is a polynomial
  of the module's, exact at whole and half numbers, and the Kaiser window's
  I₀ a running product, as a system's `sin`, `exp` and `powi` may differ in
  their last bit. Tests pin the hashes of two resampled signals and of the
  kernel's own `f64` bits, which the `f32` output can hide, and CI checks
  them on Linux, Windows and arm64 macOS.
- **The output** can pass ±1 where the input's peaks fell between its
  samples: `to_i16` (`× 32768`, rounded half away from 0, clamped to
  −32768 … 32767, so a sample read from 16 bits comes back as it was)
  clamps them, and the cook counts them.
- **Errors:** `CodecError::Pcm { kind }`, for no channels, a rate of 0 or
  above 384,000 Hz, a fall or a rise of more than 48 times, samples that
  are not whole frames, or an output past `max_decoded_bytes` at 4 bytes a
  sample, before anything is allocated.

### BMFont subset (documented, tested)

`bmfont::parse(&str, Limits)` reads a font in BMFont's text format into a
`Font`: its face, size, line height and base, its pages' size and files,
its glyphs, its kerning pairs, what each channel of the pages holds, and
its fallback glyph, if it has one. The cook turns it into the glyphs'
frames of an atlas and a font file (M5.6; below, "Font file").

- **Lines:** a tag, then `key=value` pairs, separated by spaces or tabs. A
  value is an integer, a list of integers with commas, or a string in
  double quotes, with no escapes: it ends at the first quote that a space,
  a tab or the end of the line follows, so `letter="""`, as exporters
  write the quote character, is a quote. LF or CRLF; blank lines,
  trailing spaces and a leading byte-order mark are skipped.
- **Tags:** `info` first and `common` second, each once; then `page`,
  `chars`, `char`, `kernings` and `kerning`, in any order. Any other tag is
  rejected, which also catches the XML and binary forms given by mistake.
  The keys the font asset needs must be there, each once a line; others,
  which generators add of their own, are ignored. `chnl` is 0 to 15 (the
  channels 1, 2, 4 and 8, together), and may be left out, meaning all
  four.
- **Ids:** code points when `info` says `unicode=1` (Snowb lists the ids in
  `charset` beside it) or has an empty `charset` (AngelCode's BMFont in
  Unicode, and Hiero, which writes `unicode=0` with code points);
  Windows-1252 bytes, mapped to code points, for `charset="ANSI"`. Any
  other charset is rejected, saying to export as Unicode. A `char` of id −1
  is the fallback glyph that BMFont writes when asked to.
- **Checked:** a `page` line for every page, each once; each glyph's page
  exists, and its rectangle lies inside the page; the ids of glyphs and
  kerning pairs are characters (no surrogates); each glyph and each
  kerning pair once; `chars count` and `kernings count`, where given, are
  the numbers of `char` and `kerning` lines in the file.
- **Rejected, for what the text pipeline cannot draw:** `packed=1` (glyphs
  in each channel; other values than 0 and 1 are out of range), `xFpBits`
  other than 0 (Snowb's fixed-point advances),
  a number with a fraction, and a `distanceField` line (both from
  distance-field generators).
- **Not checked here:** that the page files exist, are PNG, are
  `scaleW × scaleH`, and have safe paths; the cook does that, and checks
  their alpha (M5.6).
- **Limits:** `max_string_bytes` for each string the font keeps (the face
  and the page files; the strings of keys it ignores are not copied),
  `max_entries` for the pages, the glyphs (the fallback glyph among them,
  wherever its line is) and the kerning pairs, and for the pairs of each
  line (M11.9, ADR-0101). Each line is split into its pairs as it is
  reached, and refused at the first pair past the limit, so a limit or an
  error stops the parse there.
  Repeated keys on a line of more than 16 pairs are found at the line's
  end, and repeated pages, glyphs and kerning pairs at the file's, by
  sorting, so that no check is quadratic.
- **Errors:** `CodecError::BmFont { line, column, kind }`, with the line
  and column of the tag or pair at fault. Lines and columns start at 1,
  and columns count characters.
- **Vectors:** `crates/codec/tests/bmfont/`: hand-written files in the
  dialects of AngelCode's BMFont (Unicode, and ANSI with a fallback glyph),
  Hiero (two pages, and `unicode=0` with code points), a tool that writes
  tabs, CRLF and a byte-order mark, and the least a file can be. Error
  cases are in the unit tests of `crates/codec/src/bmfont.rs`.
- **Fuzz target:** `bmfont`, with seeds in `fuzz/corpus/bmfont/`. Bytes
  that are not UTF-8 become U+FFFD, so that every input reaches the
  parser.

### Aseprite subset (documented, tested)

`aseprite::parse(&str, Limits)` reads the data file Aseprite writes for a
sprite sheet, `aseprite -b in.aseprite --sheet out.png --data out.json
--format json-array --list-tags --list-slices`, into an `Export`: the
sheet's file name and size, its `ExportFrame`s, its `Tag`s, each expanded to
the clip it makes, and its `Slice`s, named boxes over its frames. Only the
cook reads it (M5.6, ADR-0035; slices in M17.3, ADR-0135). Checked against
Aseprite's exporter (`src/app/doc_exporter.cpp`), player
(`src/doc/playback.cpp`) and slices (`src/doc/slice.cpp`).

- **Text:** read with `json::parse`, so the JSONC leniencies pass, and a
  raw tab or carriage return in any string fails, as the JSON parser
  refuses them; Aseprite writes names and user data with only `\`, `"`
  and the newline escaped.
- **Members:** those used must be there with their types; the others
  (`filename`, `trimmed`, `app`, `version`, `format`, `scale`, a tag's
  or a slice's `color` and `data`, `layers`, a slice key's `center`, and
  what later versions add) are ignored. `frames` must be a list: the
  json-hash form is refused, saying to export with `--format json-array`.
- **Frames:** one at least. Not rotated (Aseprite never rotates). `frame`,
  the pixels' rectangle, is 1 × 1 or more and inside `meta.size`;
  `spriteSourceSize` has its size (they differ with `--inner-padding`,
  refused) and places it inside `sourceSize`, which every frame shares
  (sprites of other sizes in one export differ, refused; split layers
  share their sprite's size, and are not seen);
  `duration` is 1 to 65535 ms, as an `.aseprite` file holds it.
- **Sheet:** `meta.image` is a file name with no `/` or `\`, as Aseprite
  writes it; missing, it says to export with `--sheet`.
- **Tags:** `meta.frameTags` may be left out (no `--list-tags`). Each has
  a name that is not empty and has no `/`, no two the same (found by
  sorting); `from <= to <` the frame count; a direction of `forward`,
  `reverse`, `pingpong` or `pingpong_reverse`; and maybe `repeat`, a
  string of 1 to 5 ASCII digits of at most 65535, as Aseprite writes it
  when it is more than 0.
- **Clips**, the frames Aseprite plays:
  - no `repeat`, or 0, loops: `forward` is `from` to `to`, `reverse` `to`
    to `from`, `pingpong` `from` to `to` and back to the frame after
    `from`, so that each turning frame shows once a cycle, and
    `pingpong_reverse` the same from `to`;
  - `repeat` N plays N passes and stops on the last frame shown: a pass of
    `forward` or `reverse` is the whole tag; of a ping-pong, one way
    across it, each pass after the first going back without the frame it
    turned on;
  - a tag of one frame is that frame, once a cycle, or N times.
  - All the tags' clips together are at most `max_entries` frames: each
    tag's clip is counted, with those before it, before it is made, in 64
    bits, where the count cannot overflow.
- **Slices:** `meta.slices` may be left out (no `--list-slices`). Each has a
  name that is not empty, no two the same (found by sorting), and may have
  `keys`: each a `frame`, a whole number that fits 32 bits, later than the
  key's before it; `bounds`, a box in the canvas's pixels, whose corner may
  be off the canvas (32 bits signed) and whose size is 0 or more; and maybe
  a `pivot`, from the box's corner. A key holds from its frame until the
  next key's, and the first on the frames before it too, as Aseprite's
  `Slice::getByFrame` has it. A key whose box has no width or no height
  hides the slice (`SliceKey::is_hidden`). A key past the export's last
  frame passes.
- **Not supported, and not always detectable:** `--split-layers`,
  `--split-tags`, `--ignore-empty`, `--tag` and `--frame-range`, which
  number the export's frames apart from its tags' `from` and `to`.
- **Errors:** after the JSON, `CodecError::Aseprite { at, kind }`, with
  `at` a member path such as `frames[3].frame.w`, since the JSON tree keeps
  no line and column; the JSON's own errors keep theirs
  (`CodecError::Json`).
- **Vectors:** `crates/codec/tests/aseprite/`, written by hand as the
  exporter writes them: Aseprite 1.2 with layers and slices, 1.3 with
  repeats, `pingpong_reverse` and user data, a trimmed packed sheet with
  merged duplicates, and an export with no tags; and the sandbox's
  `assets/sprites/person.json`. Error cases, each direction's clips and
  slices of several keys are in the unit tests of
  `crates/codec/src/aseprite.rs`.
- **Fuzz target:** `aseprite`, with seeds in `fuzz/corpus/aseprite/`.
  Bytes that are not UTF-8 become U+FFFD. What it accepts must keep the
  promises above, which the target asserts.

### Atlas file reader (documented, tested)

`atlas::parse(bytes, limits)` reads the cook's `atlas/<group>.kbj`
(below, "Atlas file") into an `AtlasFile` of `Page`s and `SpriteEntry`s,
each sprite a `SpriteKind::Pivot` or `SpriteKind::Tiles` with its `Frame`s,
its `ClipEntry`s, its `PointEntry`s and its `ShapeEntry`s, each of
`PartEntry`s. The structs are `#[non_exhaustive]`: only the reader makes
them. As built in M5.5 (ADR-0033), given clips in M5.6 (version 2,
ADR-0035), and points and shapes in M17.3 (version 3, ADR-0135):

- **KBJ first**, with the KBJ decoder and its limits; a file that is not
  KBJ is a `CodecError::Kbj`.
- **The version first:** any whole number other than 3, 1 and 2 included,
  is `Version { found }`, "not supported", whatever else the file holds, so
  a later file's new members never read as wrong; an older file is cooked
  again.
- **Strict:** each object has its members and no others; one page at
  least, of 1 to 4096 a side, with a non-empty path; sprite names
  non-empty, in byte order, none twice; one frame at least each; a pivot of
  two finite numbers that fit an `f32`, or a tile size of two whole numbers
  of 1 or more, not both.
- **Frames:** whole numbers that fit 32 bits, on a page that exists and
  inside it, and inside their untrimmed cell of 1 × 1 or more (checked
  sums). An empty frame is 0 × 0 on page 0 at (0, 0) with no offset; a
  frame of one side 0 is refused.
- **Tile sets:** one frame, the whole of its page, untrimmed, a whole
  number of tiles across and down, and no clips, points or shapes.
- **Clips:** only a sprite with a pivot has `clips`, and then one at
  least; each a name, not empty and with no `/` (it would make its full
  name, `sprites/person/walk`, another's), in byte order with no two the
  same; `loop`, true or false; and one step at least, each a frame of the
  sprite and a time of 1 ms or more that fits 32 bits.
- **Points and shapes:** only a sprite with a pivot has `points` or
  `shapes`, and then one at least. Each has a name that is not empty and the
  first and last frame it is on, `from` and `to`, frames of the sprite.
  They are in byte order of their names, then by frame, and no two of one
  name are on one frame. A point has a place and an angle; a shape has 1 to
  32 parts, each one of a box, a circle or a polygon. Every number is
  finite and fits an `f32`; a box's half sizes and a circle's radius are
  more than 0 as one; a polygon has 3 to 16 points, the corners of a convex
  outline in either direction by `nadir_core::math::convex_winding`, the
  rule the collision world's `ConvexPolygon::new` goes by. So the facade
  makes a collider of any part it is given.
- **Errors** name where in the file: `CodecError::Atlas { at, kind }`, with
  `at` a member path such as `sprites[2].frames[0].w`, since a KBJ value
  carries no byte offset; empty for the file as a whole.
- **Tests:** a rule a test, from hand-written JSON text encoded to KBJ, in
  `crates/codec/src/atlas.rs`, and the sandbox's file as M5.5 and as M5.6
  cooked it, `version_1.kbj` and `version_2.kbj` in
  `crates/codec/tests/atlas/`, refused. **Fuzz target:** `atlas`, with
  seeds in `fuzz/corpus/atlas/` (the sandbox's cooked file, with its clips,
  the least a file can be, a tile set, a sheet with an empty frame, a sprite
  with clips that loop and do not, and one with points and shapes); what it
  accepts
  must keep the promises above, which the target asserts.

### Font file reader (documented, tested)

`font::parse(bytes, limits)` reads the cook's `atlas/<font>.font.kbj`
(below, "Font file") into a `FontFile`: the face, size, line height and
base, the atlas file and sprite of the glyphs' frames, its `Glyph`s by
character, its `Kerning` pairs, and its `Fallback`. The types are
`#[non_exhaustive]`: only the reader makes them. As built in M7.1
(ADR-0053); the cook reads back each font file it writes with it, and
render's `Font` asset reads it (M7.2, ADR-0054):

- **KBJ first**, with the KBJ decoder and its limits, which bound the
  glyphs and kerning pairs by `max_entries` and the strings by
  `max_string_bytes`; a file that is not KBJ is a `CodecError::Kbj`.
- **The version first:** any whole number other than 1 is
  `Version { found }`, "not supported", whatever else the file holds.
- **Strict:** each object has its members and no others, but a glyph's
  `frame`, which one with no pixels leaves out; the fallback has a frame.
- **Numbers:** whole; `size`, each `x`, `y` and `advance`, and a kerning
  pair's amount fit 32 bits signed, as BMFont's do (a negative `size` is
  BMFont's "match the characters' height"); `line_height`, `base` and the
  frames fit 32 bits unsigned.
- **Strings:** `face` may be empty, as BMFont's may; `atlas` and `sprite`
  may not.
- **Characters:** the glyphs' ids and each kerning pair's two are code
  points of characters, read as Rust's `char`: from 0 to U+10FFFF, and no
  surrogate.
- **Order:** the glyphs by character, and the kerning pairs, each a list of
  three, by their first and then their second, each after the one before
  with no two the same, as the cook writes them.
- **Not checked here:** that a frame is one of the sprite's in the atlas
  file, which the font asset reads beside it; and what BMFont does not
  promise, that a kerning pair's characters are the font's, or that
  `base` is within `line_height`.
- **Errors** name where in the file: `CodecError::Font { at, kind }`, with
  `at` a member path such as `glyphs[3].id`; empty for the file as a whole.
- **Tests:** a rule a test, from hand-written JSON text encoded to KBJ, in
  `crates/codec/src/font.rs`; four files as the cook wrote them, in
  `crates/codec/tests/font/`, checked field by field in
  `crates/codec/tests/font.rs`, and each cut at every length and with every
  byte changed:
  Unicode with kerning, a space and a clear glyph with no frames, and
  characters past ASCII; ANSI with BMFont's fallback glyph and a negative
  size; two pages; and an empty face with no glyph but BMFont's fallback.
  They are made by
  `crates/codec/tests/font/make_vectors.py`, which writes their BMFonts
  and pages and runs the cook. **Fuzz target:** `font`, with the same
  files as seeds in `fuzz/corpus/font/`; what it accepts must keep the
  promises above, which the target asserts.

### LDtk subset (documented, tested)

`ldtk::parse_project(&str, Limits)` reads a project `.ldtk`, and
`ldtk::parse_level(&str, &Project, Limits)` one of its level files,
`.ldtkl`, as LDtk 1.5.3 saves them, into a `Project` of `TilesetDef`s,
`LayerDef`s, `EntityDef`s and `Level`s, each level's `LayerInstance`s with
their `TileInstance`s and `EntityInstance`s, and fields as
`FieldInstance`s: a type's name and the JSON value. The types are
`#[non_exhaustive]`. As built in M5.7 (ADR-0038), for the cook only:

- **JSON first**, with the JSON parser and its limits; its errors keep
  their line and column.
- **The version first:** a `jsonVersion` of 1.5.x, three numbers, the first
  two 1 and 5; any other, whatever else the file holds, is
  `Version { found }`: "LDtk 2.0.0 is not supported: save the project with
  LDtk 1.5.3" (`ldtk::VERSION`).
- **Members:** those the types hold, with their types; one that may be
  `null` may be left out too, as LDtk's schema allows; the others LDtk
  writes, or adds later, are ignored. A non-empty `worlds`, Multi-Worlds,
  is refused. `imageExportMode` is one of LDtk's four values. No check is
  quadratic: definitions are found by their uids sorted, and IntGrid values
  among their layer's sorted.
- **Level files, many:** `ldtk::LevelReader::new(&Project)` sorts the
  project's definitions and the `iid`s of its levels saved apart once, and
  its `parse(&str, Limits)` reads each level file as `parse_level` does,
  finding each definition by a binary search. `parse_level` sorts them
  again for each file, so a project of many definitions and level files
  read with it alone takes time that grows with their product (M11.9,
  ADR-0101).
- **Definitions:** tile sets, layers and entities each of a uid of their
  own; a tile set's grid of `__cWid` × `__cHei` at most `max_entries`
  tiles, and its `customData` of tiles it has; a layer definition's
  `tilesetDefUid`, if any, a tile set the project has; IntGrid values of
  1 or more.
- **Levels:** a size of 1 pixel or more a side; `__bgColor` `#rrggbb`. In a
  project, a level has an `externalRelPath` exactly when its
  `layerInstances` is `null`, and every level does when `externalLevels`
  is true, none otherwise.
- **Layers:** of a definition the project has, and of its type; a grid of at
  most `max_entries` cells; an IntGrid's `intGridCsv` one value a cell, row
  by row, each 0 or one of its definition's, and any other layer's empty.
  A tile (`gridTiles`, `autoLayerTiles`) is of the layer's tile set
  (`__tilesetDefUid`), which a layer with tiles must have; its `f` 0 to 3;
  its `a` 0 to 1. An entity's `defUid` is a definition the project has.
  A layer's own offset, `pxOffsetX` and `pxOffsetY` (`own_offset`, which
  the writer needs for a level's size), is a whole number that fits an
  `i32`, and 0 when left out.
  Two tiles in one cell are kept, in the order they are drawn: the cook
  refuses them (below, "LDtk levels").
- **Level files:** one level, with its layers, checked against the
  project's definitions; its `iid` one of the project's levels saved
  apart.
- **Errors** name where in the file: `CodecError::Ldtk { at, kind }`, with
  `at` a member path such as `levels[0].layerInstances[2].gridTiles[5].t`.
- **Tests:** `crates/codec/tests/ldtk.rs`, on projects that
  `crates/codec/tests/ldtk/make_vectors.py` writes from LDtk 1.5.3's JSON
  schema, with every member it requires (no LDtk editor wrote them): one
  level of each layer type, with an entity's field of each type, tiles by
  rules and by hand, two in one cell; a project that saves its two levels
  apart, and their level files; each rule broken on a copy, and other
  versions. **Fuzz target:** `ldtk`, each input read as a project and as a
  level file of the seed `external.ldtk`, with seeds in
  `fuzz/corpus/ldtk/`; what it accepts must keep the promises above, which
  the target asserts.

### LDtk writer (documented, tested)

`ldtk::Writer` writes a level of an LDtk project back with its edits, for
the studio's level editor (M12.6). It replaces, in the text of the file as
read, only the text of the values an edit changed, so that a file written
with no edit is the same bytes, and a saved file differs from the one read
by the edit alone: LDtk's layout, the members neither LDtk nor the cook
reads, and the digits of each number stay as they were. Built in M12.5
as described here (ADR-0111):

```rust
impl Writer {
    /// Reads a project as `parse_project` does, and keeps its text.
    pub fn new(text: &str, limits: Limits) -> Result<Writer, CodecError>;
    /// The project, as `parse_project` reads it.
    pub fn project(&self) -> &Project;
    /// A new entity of a definition, as LDtk places one in `layer`.
    pub fn entity(&self, layer: &LayerInstance, definition: i64, iid: &str,
                  px: [i32; 2]) -> Result<EntityInstance, CodecError>;
    /// A level made `width` × `height` pixels, as LDtk resizes one.
    pub fn resize(&self, level: &Level, width: u32, height: u32)
                  -> Result<Level, CodecError>;
    /// The level written with its edits: into the project's text, or
    /// into `level_file`'s for a level saved apart, its size into the
    /// project's too.
    pub fn write(&self, level: &Level, level_file: Option<&str>)
                 -> Result<Written, CodecError>;
}

#[non_exhaustive]
pub struct Written { pub project: String, pub level_file: Option<String> }
```

**Why this way.** nadir-codec's JSON parser keeps values, not text: a
project parsed and written whole takes another layout, and a number keeps
its value but not its digits (`0.50` comes back as `0.5`). The sandbox's
`assets/levels/field.ldtk` is 3,360 lines in LDtk's own layout, which
the first save would rewrite. So the parser records where each value is
(`parse_spans`, in the JSON section above), and the writer compares the
level it is given with the level the file holds, value by value. Where
they differ, it replaces that value's text, and it refuses any edit it
does not write rather than lose it. The cost: the writer computes LDtk's
derived members by hand, from LDtk 1.5.3's source, and must follow LDtk
if they change.

**What LDtk reads.** On load, LDtk 1.5.3 reads an entity's `iid`,
`defUid`, `px`, `width`, `height` and `fieldInstances`, and a field's
value only from `realEditorValues`. It reads no member whose name starts
with `__`, and computes them all again when it saves. The writer writes,
for each edit, the members LDtk reads, and the `__` members this crate's
reader reads, as LDtk computes them:

| Edit | What the writer writes |
| :- | :- |
| An IntGrid's cells | `intGridCsv`, on one line with no space, as LDtk does: one value a cell, each 0 or one of the layer's values |
| A tile layer's tiles placed by hand: added, removed, reordered | `gridTiles`. A tile as read keeps its text. A new one is written as LDtk writes one: `{ "px": [32,0], "src": [2,19], "f": 0, "t": 7, "d": [2], "a": 1 }`, with `d` its cell, `cx + cy × cells across`, and `src` its corner in the image, `padding + column × (tile size + spacing)` (`TilesetDef::tile_source`, `TileInstance::new`) |
| An entity moved | `px`, its cell `__grid`, and its place in the world, `__worldX` and `__worldY`, where it has them |
| An entity deleted | its text, and one separator of the list beside it |
| An entity added (`Writer::entity`) | one line, its members in LDtk's order, with `__worldX` and `__worldY` in a world laid out freely or as a GridVania (`worldLayout` `Free` or `GridVania`) |
| A field's value | `__value`, which the cook reads, and `realEditorValues`, which LDtk reads: `[{ "id": "V_Int", "params": [3] }]`, with `V_Float`, `V_Bool` or `V_String`, and `[null]` for null |
| A level's size (`Writer::resize`) | the level's `pxWid` and `pxHei`, and the project's too for a level saved apart; each layer's `__cWid` and `__cHei`; an IntGrid's cells; each tile's `d`; the entities left |

LDtk's rules that the writer follows:

- **Cells across and down:** `ceil((level size − the layer's own offset)
  / cell size)`, as LDtk counts them when a level is resized. A layer
  offset by a whole cell or more is refused: LDtk would move it.
- **An entity's cell:** its place, less one on an axis where its pivot is
  1, over the cell size, rounded toward zero, as Haxe's `Std.int` rounds:
  a marker at `[-24, -1]` with its pivot at its top-left corner is in
  cell `[-1, 0]`. Its place in the world is its place plus its level's.
- **A field not set** (`realEditorValues` `[]`) has the `__value` LDtk
  exports: its definition's default (`defaultOverride`); with none, `null`
  if it may be null (`canBeNull`), or else its type's zero (`0`, `0.0`,
  `false`, `""`). An enum with no default is `null`, and a file path is
  `null` whatever its default, since LDtk gives a file path none.
  `Writer::entity` gives each field of a new entity this value, with
  `realEditorValues` `[]`.
- **A resize** keeps a level's top-left corner where it is. Cells and
  tiles outside the new size are dropped, and new cells are 0. An entity
  whose place is outside the level is dropped, unless its definition lets
  it be out of bounds (`allowOutOfBounds`).

**What it refuses**, each with `CodecError::Ldtk { at, kind }` naming the
member, in the level as written, and nothing written:

- a level the project does not have (`NoSuchLevel`); a level saved apart
  written without its level file (`SavedApart`), one kept in its project
  written with one (`NotSavedApart`), or another level's file
  (`WrongLevelFile`);
- an edit it does not write (`NotEditable`): a level's name, uid, place,
  color, path or fields; a layer's members; an entity's name, definition,
  pivot or size; cells across or down that a size does not give;
- an edit to a layer that LDtk's auto-layer rules make tiles of or read
  the cells of, or that holds tiles they made (`AutoRules`), whose tiles
  LDtk would not make again. `Writer::new` reads the rules leniently, and
  a rule it cannot read counts as one. A level with such a layer is not
  resized;
- a size of 0 (`OutOfRange`), or of more cells than `max_entries`
  (`TooManyCells`); a layer of other cells than a size gives it
  (`CellCount`);
- cells: other than one a cell (`WrongLength`), or a value the layer does
  not define (`NoSuchIntGridValue`);
- tiles: one the set lacks (`NoSuchTile`), flipped past 3 (`OutOfRange`),
  not opaque (`NotOpaque`), off the layer's grid (`OffGrid`), or of
  another corner than its tile's (`WrongSource`); tiles in a layer of no
  tile set (`TilesWithoutTileset`);
- entities: in a layer that is not an entities layer
  (`NotAnEntityLayer`); of no definition (`NoSuchEntity`); of an `iid`
  that the file, or a level file's project, already has
  (`DuplicateIid`); of another name, pivot, size or fields than their
  definition's (`NotEditable`);
- field values: of a field the entity's definition does not have
  (`NoSuchField`); of a type it does not write (`UnsupportedField`): it
  writes `Int`, `Float`, `Bool`, `String`, `Multilines`, `FilePath`, and
  local and external enums, and none of them as arrays, and no `Color`,
  `Point`, `EntityRef` or `Tile`; of another type (`WrongType`); an `Int`
  past an `i32` (`OutOfRange`); `null` where the field may not be null
  (`NotNullable`); a value its enum does not have (`UnknownValue`); and a
  string with a backslash, a quote or a control character, a line break
  among them (`EscapedString`), since LDtk escapes `realEditorValues`'
  strings twice, a quirk not yet checked against LDtk itself.

**What it leaves to LDtk.** Members that neither LDtk nor the cook reads
are left as read: a level's `__neighbours` and `__bgPos`, and the
project's `toc`, which LDtk computes again when it saves. `write` does
not check that an entity is inside its level: `resize` drops those LDtk
would. A writer keeps the text it was made from: to write a level again,
make a writer of the text written.

**Invariants:**

1. A writer is made of every project `parse_project` reads, and its
   `project()` is what `parse_project` reads.
2. A level, or a level file, written with no edit is the same bytes.
3. An edit written reads back through the reader as made, but for a
   moved entity's cell, which is the one LDtk gives its place.
4. The text outside the values an edit changed is kept, byte for byte.
5. An edit the writer refuses names where and why, and writes nothing.

**Tests:** `crates/codec/tests/ldtk_writer.rs` (invariants 2 to 5), on
`writer.ldtk` and `writer_apart.ldtk`, which
`crates/codec/tests/ldtk/make_vectors.py` writes in LDtk's layout: a
GridVania world, entities with a field of each type the writer writes,
with defaults, one out of bounds, a tile set with spacing and padding, a
layer of cells of 8 offset by less than a cell, and the same project
saving its level apart in a world laid out in a line, with no world
places. It also writes back the reader's vectors and the sandbox's
`assets/levels/field.ldtk`. **Fuzz target:** `ldtk` (invariants 1 to 3,
and 5 as an LDtk error, never a panic), on every input that reads as a
project or as a level file of the seed `external.ldtk`: it writes each
level back with no edit, then with each kind of edit alone (a resize, a
cell, a tile removed and one added, an entity moved, deleted, given
another whole number, and added).

### CSV subset (documented, tested)

`csv::parse(&str, Limits)` reads a table in CSV, comma-separated values,
into a `Table`: the names of its `columns`, and its `rows`, each a `Row` of
the `line` it starts on and its `cells`. It is for the cook only, as PNG and
LDtk are, so that designers can keep a game's balance numbers in
spreadsheets (ADR-0104; `docs/space-fleet-games.md`, G17). As built in
M17.1:

- **The grammar is RFC 4180's**, with two additions, UTF-8 and lines that
  end with LF: cells between commas, rows on lines, and a header first.
  The last line may have no ending. A leading byte-order mark, which Excel
  writes, is skipped.
- **Cells are text.** A number, a list or an empty cell gets its meaning
  from the table's schema (M17.2; below, "Table schemas"). Spaces are part
  of a cell. A cell in quotes may hold commas, line breaks, kept as
  written, and doubled quotes, each one quote in the cell. `""` and a cell
  of nothing are the same empty cell, as spreadsheets do not keep them
  apart.
- **The header's names are kept as written.** An empty name, and one that
  is there twice, as in the RFC's own example, are not the reader's to
  refuse: the cook does, where it keys records by them (M17.2).
- **Rejected:**
  - an empty file, which has no header;
  - a row of more or fewer cells than the header. A blank line is a row of
    one empty cell, by the grammar, so it is rejected unless the table has
    one column;
  - a quote in a cell that does not start with one, anything but a comma
    or the end of the line after a closing quote, and a quoted cell with
    no closing quote;
  - a carriage return with no line feed after it, outside quotes;
  - a control character (U+0000 to U+001F and U+007F), in quotes or not,
    but for the line breaks above. A tab is one, so a file separated by
    tabs is rejected at its first tab.
- **Not found out here:** a file separated by semicolons, as Excel writes
  in countries whose decimal sign is a comma. It reads as a table of one
  column, whose name no schema has.
- **Limits:** `max_entries` rows, the header aside, and `max_entries`
  columns; `max_string_bytes` in a cell or a name; and
  `max_decoded_bytes` for the table, counted as "Limits" says, below.
  Each is checked before the memory is allocated.
- **Errors:** `CodecError::Csv { line, column, kind }`. The line and the
  column start at 1, and the column counts characters in the line; it is
  not the table's column. Too few cells is an error at the row's first
  cell, too many at the first one past the header's, and a quoted cell
  with no end at its opening quote.
- **Speed:** a table of 100,000 rows of six cells, 5.9 MB, takes about
  105 ms, and one of 10,000 rows about 5 ms (release build, medians of
  seven, i7-11800H, Linux). A place in the text keeps the offset of its
  line's start, and the column is counted only for an error, so a long
  line is not read again for each of its cells.

**Invariants:**

1. Each row has as many cells as the table has columns, at least one.
2. Rows are in the file's order, each on a later line than the one before.
3. A table written as CSV, however its cells are quoted and its lines
   ended, reads back the same.
4. A table is read within limits of exactly its size, and not with one
   less.

**Tests:** the seven examples of RFC 4180, section 2, a game's table and a
spreadsheet's export, in `crates/codec/tests/csv/`; tables made at random
and written in every way the format allows (invariants 1 to 3), and damaged
vectors, whose errors must name a place in the file, in
`crates/codec/tests/csv.rs`, which holds the notice the RFC's examples
keep (ADR-0037); and each error and each limit, at it and one past it, in
`crates/codec/src/csv.rs`. **Fuzz target:** `csv`, with seeds in
`fuzz/corpus/csv/`: the vectors, and a table of one column with blank
lines. It asserts the invariants, writing each table again with every cell
in quotes. Bytes that are not UTF-8 become U+FFFD, so that every input
reaches the parser.

### Level file reader (documented, tested)

`level::parse(bytes, limits)` reads the cook's `levels/<name>.klvl`
(below, "Level file") into a `LevelFile` of `TilesetEntry`s (with their
`Animation`s), `LayerEntry`s (with their `Cell`s), a `GridEntry`,
`TallEntry`s, `EntityEntry`s and `Bounds`. The types are
`#[non_exhaustive]`. As built in M5.7 (ADR-0038):

- **KBJ first**; a file that is not KBJ is a `CodecError::Kbj`.
- **The version first:** any whole number other than 2 is `Version
  { found }`, "not supported", whatever else the file holds. Version 1,
  from before entities had ids (M9.7, ADR-0078), is refused as any other:
  cook the level again.
- **Strict:** each object has its members and no others; `grid`, `music`,
  `ambience` and `camera` may be left out.
- **The rules** are the format's, below: sizes, channels, assets in byte
  order, each tile set's atlas among them, at most 65535 tiles a set,
  animations in order and apart, one cell for each of a layer's and the
  grid's, each cell's tile of its set and its flips 0 to 3, tall blocks
  inside their set, prefab and component names, no `null` override, and
  each entity's `id` from `level::MIN_ID`, 2^62, to 2^63 − 1, which no
  entity before it in the level has (`DuplicateId`), checked with an
  ordered set, not a hash map: `FxLikeHasher` has no seed, and ids made
  to collide in a hash map would make the check quadratic (M11.8).
- **Errors** name where: `CodecError::Level { at, kind }`, such as
  `layers[0].cells[130]` or `entities[2].overrides.Health`. An
  override's name in `at`, and a name in the error's text, are cut to
  their first 64 characters, then `…`; the error's fields keep the whole
  name (M11.8).
- **Tests:** a rule a test, from hand-written JSON text encoded to KBJ, in
  `crates/codec/src/level.rs`. **Fuzz target:** `level`, with seeds in
  `fuzz/corpus/level/`, cooked from JSONC by the cook's data pipeline: a
  level of every member, the least a level can be (a size and a
  background, and empty lists), and one of two tile sets and layers, mirrored
  every way; and the sandbox's field, `field.klvl`, as the cook writes it
  from `assets/levels/field.ldtk` (M5.9). The target asserts the promises
  above. Since version 2 (M9.7), the first three seeds' entities have ids
  from 2^62 up, in their order, and `field.klvl` is the field as the cook
  of M9.7 writes it.

### Prefab file reader (documented, tested)

`prefab::parse(bytes, limits)` reads a cooked prefab,
`data/prefabs/<name>.kbj` (below, "Prefab file"), and `prefab::read(&Value)`
the same from a value, so that the cook can check a prefab's JSONC before
it writes it, into a `PrefabFile`: its name, the one it extends, and its
components' values in the file's order, which nadir-scene reflects. As
built in M5.7 (ADR-0038):

- **Strict:** `name` and `components`, `extends` if it has a base, no
  other member.
- **Names:** a prefab's, and its base's, lowercase ASCII letters, digits and
  `_` (`prefab::is_name`), the base not its own; a component's, an ASCII
  letter then letters, digits and `_` (`prefab::is_component_name`), as a
  type's `TYPE_NAME` is.
- **No `null`:** a component's value is not `null`, as version 1 has no way
  to remove a base's component.
- **Errors** name where: `CodecError::Prefab { at, kind }`, such as
  `components.Health`.
- **Tests:** beside the reader, in `crates/codec/src/prefab.rs`. **Fuzz
  target:** `prefab`, with seeds in `fuzz/corpus/prefab/`: a prefab with a
  base, its base, and one with no components.

### Emitter file reader (documented, tested)

`emitter::parse(bytes, limits)` reads a cooked particle emitter file,
`data/particles/<name>.kbj` (below, "Particle emitters"), and
`emitter::read(&Value)` the same from a value, so that the cook can check
an emitter's JSONC before it writes it, into an `EmitterDef`, which
nadir-render's particle pools run on (`render.md`, "Particles"). As built
in M14.2 (ADR-0122: at most 20,000 particles alive at once, which is the
largest `capacity`):

```
{ "capacity": 400,                              // particles alive at once, 1 to 20,000
  "rate": 60,                                   // optional, 0: particles a second
  "bursts": [{ "at": 0, "count": 30 }],         // optional: particles at once, seconds in
  "lifetime": [0.4, 0.8],                       // seconds, from the first to the second
  "speed": [40, 120],                           // world units a second
  "spread": [-0.5, 0.5],                        // optional, [0, 0]: radians from its direction
  "drag": 2,                                    // optional, 0: speed lost, a second
  "acceleration": [0, 30],                      // optional, [0, 0]: world units a second²
  "scale": [[0, 1], [1, 0]],                    // [time of life, times the frame's size]
  "color": [[0, "#ffd040"], [1, "#ff400000"]],  // [time of life, sRGB color]
  "clip": "effects/spark",                      // the atlas clip it shows
  "blend": "additive",                          // optional, "alpha"; or "multiply"
  "layer": 5 }                                  // optional, 0: 0 to 255
```

- **Strict:** the 13 members above and no others; `capacity`, `lifetime`,
  `speed`, `scale`, `color` and `clip` are needed.
- **Numbers:** finite, and each fits an `f32`. `capacity` is a whole
  number from 1 to `MAX_PARTICLES` (20,000); `rate`, `drag`, the speeds
  and the scales are 0 or more; the lifetimes are above 0; `layer` is a
  whole number from 0 to 255. `rate` is kept as an `f64`, as the file
  gives it, so that the count of particles in a time is exact: an `f32`
  would hold 0.7 as 0.69999999.
- **Ranges:** `lifetime`, `speed` and `spread` are two numbers, the first
  not above the second; each particle takes a number between them.
- **Bursts:** at most 32 (`MAX_BURSTS`), in the order of their `at`, each
  of a whole `count` from 1 to the capacity. `at` is seconds, 0 to 86,400
  (a day), kept to the millisecond. An emitter has a rate above 0, a
  burst, or both: one with neither makes nothing, and is refused.
- **Curves:** `scale` and `color` have 1 to 8 keys (`MAX_KEYS`), each a
  time of life from 0 to 1 and a value, each time above the one before it.
  A color is `#rrggbb` or `#rrggbbaa`, sRGB, as a `Color` is written in a
  prefab.
- **The clip:** a name, not empty. The reader cannot know the game's
  clips, so the facade checks it as it draws (M14.3, ADR-0123): an
  emitter whose clip is not in `Clips`, or has a frame with no
  placement, draws nothing, with a warning logged once, until the clip
  is there.
- **Errors** name where: `CodecError::Emitter { at, kind }`, such as
  `bursts[1].count` or `color[0][1]`, with an `emitter::ErrorKind` for
  what is wrong.
- **Tests:** beside the reader, in `crates/codec/src/emitter.rs`: each
  rule broken once with its exact place and kind, the defaults, KBJ and
  JSONC read alike, and every member given each kind of value, read or
  refused without a panic. **Fuzz target:** `emitter`, with seeds in
  `fuzz/corpus/emitter/`: a spark with every member, a file with only the
  needed ones, and a smoke at the limits (20,000 particles, bursts alone,
  eight keys a curve).

### UI style file reader (documented, tested)

`ui_style::parse(bytes, limits)` reads a cooked UI style file,
`data/ui/<name>.kbj` (below, "UI styles"), and `ui_style::read(&Value)`
the same from a value, so that the cook can check a style's JSONC before
it writes it, into a `UiStyleDef`. As built in M15.4 (ADR-0131: one file
gives the look of the game UI toolkit and of the menu kit):

```
{ "font": "atlas/fonts/menu.font.kbj",          // the cooked font of every text
  "atlas": "atlas/fonts.kbj",                   // the cooked atlas of the sprites below
  "white": "fonts/white",                       // the white sprite every box is drawn of
  "panel": { "sprite": "fonts/panel",           // optional: a panel's frame; the texels
             "border": [4, 4, 4, 4] },          //   its left, top, right and bottom keep
  "button": { "sprite": "fonts/button",         // optional: a button's
              "border": [3, 3, 3, 3] },
  "padding": 3, "gap": 2, "row": 14,            // optional sizes, in UI units
  "slider": 80, "track": 4, "scroll_bar": 4, "wheel": 14,
  "colors": { "panel": "#0e121ee8",             // optional, and so is each: sRGB
              "widget": "#242c44", "focus": "#405894", "pressed": "#181e30",
              "selected": "#605028", "accent": "#f0c850", "text": "#f0f0f0",
              "title": "#ffde7c", "dim": "#9ca4b6", "track": "#0e121e",
              "shade": "#00000090", "accepts": "#307040", "refuses": "#782828" } }
```

- **Strict:** the 13 members above and no others; `font`, `atlas` and
  `white` are needed, and so are both members of a frame.
- **Left out:** a frame, a size or a color that a file leaves out is
  `None` in the `UiStyleDef`, and the toolkit's own is used
  (`UiStyle::new`; the values above are those, but for the frames, which
  it has none of).
- **Paths:** `font` ends in `.font.kbj`, and `atlas` in `.kbj` but not in
  `.font.kbj`. A sprite's name is not empty. The reader cannot know the
  game's files, so the facade checks that they are there, and that the
  atlas has the sprites, as it loads them.
- **Numbers:** finite, from 0 to `MAX_SIZE` (4,096), and `row` and
  `slider` above 0. A border is four of them, in texels.
- **Colors:** `#rrggbb` or `#rrggbbaa`, sRGB, as a `Color` is written in a
  prefab.
- **Errors** name where: `CodecError::UiStyle { at, kind }`, such as
  `panel.border[2]` or `colors.focus`, with a `ui_style::ErrorKind` for
  what is wrong.
- **Tests:** beside the reader, in `crates/codec/src/ui_style.rs`: each
  rule broken with its exact place and kind, what a file leaves out, and
  KBJ and JSONC read alike. **Fuzz target:** `ui_style`, with seeds in
  `fuzz/corpus/ui_style/`: a file with only the needed members, one with
  some, and one with all.

### Pack file reader (documented, tested)

`kpak::header(start, file_size, limits)` reads a pack's first 32 bytes,
`kpak::toc(&header, bytes, limits)` its TOC from the `toc_size` bytes at
`toc_offset`, and `Toc::decode(index, stored, limits)` an entry from its
stored bytes, so that a reader of a file takes only the parts it needs;
`kpak::parse` and `Toc::read` do the same for a pack in memory.
`Toc::find(path)` is a binary search of the path hashes; with a string
table, an entry of another path is not found. The format is below
(`nadir-assets`, "Pack file `.kpak` (version 1)"). As built in M5.11
(ADR-0041):

The checks run in the order below, and the first that fails is the error:

- **The header:** the magic, then the version (any other is not
  supported), the flags (bit 0 only) and the reserved field; at most
  `max_entries` entries, the 1,000,000 pack entries of "Limits"; the TOC at
  a multiple of 16 after the header, with room for its entries (exactly,
  without a string table), at most `max_decoded_bytes`, and ending where
  the file does.
- **The TOC:** its size, the header's, and its CRC-32; at most
  `max_entries` entries; then each entry in turn: its codec, 0 or 1, its
  reserved bytes, its stored bytes between the header and the TOC at a
  multiple of 16, both sizes at most `max_decoded_bytes`, a stored entry's
  two sizes equal, and its path hash greater than the one before it (so
  none twice); then entries that share bytes only as one blob (the same
  offset, sizes, codec and CRC); then each path of the string table UTF-8,
  not empty, and of its entry's hash; nothing after the last.
- **An entry:** the CRC-32 of its stored bytes, before they are
  decompressed, so that a damaged entry is `ErrorKind::Damaged`, which
  names its path; a KLZ stream that cannot be read under a right CRC is
  `BadStream`, which names it too.
- **Not checked:** the bytes between entries (the writer's padding), and
  whether a path is an asset path, which nadir-assets checks of the paths
  it asks for.
- **Errors** say where: `CodecError::Kpak { offset, kind }`, at the byte in
  the file of the field that is wrong, or of the entry's bytes.
- **Test vectors:** `crates/codec/tests/kpak/`, written field by field by
  `make_vectors.py`, which shares no code with the reader, and read by
  `crates/codec/tests/kpak.rs`: 6 packs that read (no entries; two; two
  with no string table; blobs shared and an empty file; 42 entries, one
  with a path of 300 bytes; a KLZ entry larger than its data), 31 that
  each break a rule of the format, with the error and its byte, and 3
  whose TOC reads but one entry does not (damaged, with and without a
  string table, and a bad KLZ stream). Each broken pack breaks only its
  rule, its checksums right, where it can; one whose rule cannot be
  broken alone, such as an entry count no file of its size could hold,
  breaks rules checked after it too, and is refused by its own.
  Every prefix of three of them, and each with a bit changed, reads or is
  refused without a panic.
- **Fuzz target:** `kpak`, with seeds in `fuzz/corpus/kpak/`: the 5 packs
  that read, the damaged one and the bad stream. Its TOCs and entries are
  at most 1 MiB, as `klz`'s streams are. It reads each input, then a
  repaired copy: the header's magic, version, reserved field and unknown
  flags restored; the TOC found again from the end when its offset is
  lost, moved to a multiple of 16 by zeros before it; its size and its
  entry count mended; each entry's path hash taken from its path, and the
  entries put back in order; every CRC rewritten. It asserts what
  `PackSource` relies on: the TOC of the header, the same read whole or in
  parts; its entries in order of their hashes, inside the data region at a
  multiple of 16, a stored one of its raw size; each path of its entry's
  hash, and found by it; each entry read to its raw size, its stored bytes
  if stored, or refused as damaged or a bad stream, and nothing else. Of
  the first 20,000 inputs a run with the default seed mutates from the
  seeds, 487 read as they are and 3,368 once repaired; 303 reach an
  entry's KLZ stream as they are, and 1,639 repaired.

### Save file reader and writer (documented, tested)

`ksav::header(bytes, limits)` reads and checks a save file, `<slot>.ksav`,
but for its payload's KBJ, for a list of saves; `ksav::parse` decodes the
payload too; `ksav::read(&Value)` checks version 1's payload into a
`SaveData`, and `SaveData::to_value` writes it back; `ksav::encode(game
version, saved_at, &payload, limits)` writes a file. nadir-scene reads and
writes saves with them (`docs/subsystems/scene.md`, "Saves"). As built in
M9.4 (ADR-0068):

```text
header (24 bytes):
  "KSAV" | version u16 (1) | game_version_len u16 | crc32 u32
  | saved_at i64 | payload_size u32
game version: game_version_len bytes of UTF-8
payload: payload_size bytes of KBJ, to the end of the file

{ "next_id": 12,
  "globals": { "Score": { "points": 40 } },
  "entities": [ { "id": 3, "prefab": "slime",
                  "components": { "Health": { "current": 4, "max": 12 } } } ] }
```

Numbers are little-endian; `saved_at` is in seconds since 1970-01-01 UTC;
the CRC-32 covers every byte after it, so a damaged time or game version
is caught as a damaged payload is. The checks run in the order below, and
the first that fails is the error:

- **The container** (`header`): the magic; a whole header; the version,
  1 to `ksav::VERSION` (an older one is read for its reader to migrate:
  none is older yet; a newer one is not supported); the game version
  within the file; a payload of at most `max_decoded_bytes` that ends where
  the file does; the CRC-32; the game version UTF-8. `parse` then decodes
  the KBJ within the limits; a KBJ error is `BadPayload`, at its byte in
  the file.
- **The payload** (`read`): an object of `next_id`, `globals` and
  `entities` and no other member; `next_id` a save id; `globals` an object
  of type names (`prefab::is_component_name`); `entities` an array of
  objects of an `id`, unique, `components`, an object of type names, a
  `prefab` if the entity has one (`prefab::is_name`), and no other member.
  A save id is a `u64` as reflection writes one: an integer of 0 or more,
  or, past what an `i64` holds, a string of its digits with no leading zero
  (`ksav::id_value`, `ksav::read_id`). Last of each object's checks, after
  its entities' for the payload: its members in the order
  `SaveData::to_value` writes them, `next_id`, `globals`, `entities`, and
  an entity's `id`, `prefab`, `components` (`OutOfOrder`), so that every
  save has one payload, as it has one encoding (ADR-0112). Values are any,
  `null` too: their types check them where the game reflects them.
- **The writer** refuses a game version over 65,535 bytes, and a payload
  whose KBJ is over `max_decoded_bytes`, so that what it writes reads with
  the same limits. Every save has one encoding: a file that reads, written
  again from its header and payload, is the same bytes.
- **Errors** say where: `CodecError::Ksav { offset, kind }` at the byte of
  the field that is wrong, `CodecError::KsavData { at, kind }` at a path
  such as `entities[2].id`, and `CodecError::KsavEncode { kind }`.
- **Test vectors:** `crates/codec/tests/ksav/`, written field by field by
  `make_vectors.py` with a KBJ writer of its own, sharing no code with the
  reader, and read by `crates/codec/tests/ksav.rs`: 5 saves that read (no
  entities and an empty game version; two entities, one of a prefab;
  ids past an `i64`, a time before 1970 and a game version of two-byte
  UTF-8; every kind of value; 300 entities), each with its payload as
  JSON beside it, and each written again byte for byte; 19 that each break
  a rule of the container, with the error and its byte; and 28 whose
  payload breaks a rule of version 1's, with the error and its place, four
  of them on the order of the members (ADR-0112).
  Every prefix of the four small ones is refused, and so is each with any
  one bit changed.
- **Fuzz target:** `ksav`, with seeds in `fuzz/corpus/ksav/`: the 5 saves
  that read, and the 3 inputs that the nightly runs of December 9 to 11,
  2026 found, payloads whose members were out of order, which the reader
  took until ADR-0112 (`members_out_of_order*.ksav`). It reads each
  input, then a copy with its header mended (the magic and version
  restored, the game version's length cut to the file, the payload's size
  made the rest, the CRC rewritten), and asserts what
  nadir-scene relies on: the header read alone as the file reads it; a
  version from 1 to the newest; a payload that ends where the file does;
  the file written again the same bytes; a payload that reads written
  back as it was, the file written again from what it reads the same
  bytes too (compared as bytes, as a NaN never equals itself), its ids
  unique, its names names. A run of 120 s with the default seed tried
  3,167,130 inputs (M9.4).

### Settings file reader and writer (documented, tested)

`settings::read(text, &defaults, limits)` reads `settings.jsonc`, the
settings a player chose, over the game's defaults, into a `Settings`, with
a `Warning` for each member it did not take as it was, and the file's
value tree; `settings::write(&settings, Some(&source))` writes the text
back over that tree. The facade reads the file as the game starts and
writes it after each frame that changed a setting (`App::run`,
`docs/01-architecture.md`, "Configuration and user data"). As built in
M9.3 (ADR-0077):

```jsonc
// The game's settings. The game reads this file as it starts, and
// writes it again when a setting changes: it keeps the members it does
// not know, but not comments.
{
  "version": 1,
  "display": { "fullscreen": false, "vsync": true },
  "audio": { "music": 100, "sfx": 80, "ui": 100, "ambience": 60 },
  "ui": { "scale": null, "language": "en" },
  "input": {
    "deadzones": { "stick_inner": 0.2, "stick_outer": 0.95, "trigger": 0.1,
                   "press": 0.5, "release": 0.4 },
    "bindings": {
      "move": [{ "keys": { "up": "W", "down": "S", "left": "A", "right": "D" } },
               { "stick": "Left" }, null, null],
      "shoot": [{ "pad_axis": "RightTrigger", "sign": "+" }, { "mouse": "Left" }]
    }
  },
  "log": { "level": "info", "targets": { "nadir_render": "debug" } }
}
```

What each setting takes:

| Setting | Takes |
| :- | :- |
| `display.fullscreen`, `display.vsync` | `true` or `false` |
| `audio.music`, `audio.sfx`, `audio.ui`, `audio.ambience` | a bus's volume in percent: a whole number from 0 to 100 |
| `ui.scale` | `null`, for a scale from the window's scale factor, or a number from 1/8 to 64, where the renderer holds a free scale |
| `ui.language` | a language tag: 1 to 35 ASCII letters, digits and `-` (`settings::is_language`); whether the game has that language is the game's to check |
| `input.deadzones.stick_inner`, `stick_outer`, `trigger`, `press`, `release` | a number from 0 to 1, each alone; their rules together (`stick_inner < stick_outer`, `release <= press`) are nadir-input's |
| `input.bindings.<action>` | an array of at most 4 slots, each `null` (empty) or a binding; slots past its end are empty |
| `log.level` | the level of every log target without one of its own: `"error"`, `"warn"`, `"info"`, `"debug"` or `"trace"` |
| `log.targets.<module path>` | that target's level, for a module path such as `nadir_render::batch`: parts of ASCII letters, digits and `_` joined by `::`, at most 256 bytes; at most 1,024 targets (`MAX_TARGETS`) |

A binding is an object whose member says what it is: `{"key": "W"}`,
`{"mouse": "Left"}`,
`{"keys": {"up": "W", "down": "S", "left": "A", "right": "D"}}`,
`{"pad": "A"}`, `{"pad_axis": "LeftY", "sign": "-"}` (a trigger has only
`"+"`) or `{"stick": "Left"}`. Keys, buttons and axes go by their names
in nadir-core (`Key::name` and the others), which are the variants' and
case-sensitive. Which kinds of action a binding drives is the game's to
check, as the reader does not know the actions' kinds.

The reader is lenient, because a player may edit the file by hand and
another version of the game may have written it:

- **Refused whole** (a `CodecError`, and the game uses its defaults): text
  over 1 MiB (`ErrorKind::TooLarge`), not JSONC (`CodecError::Json`), not
  an object (`NotAnObject`), with no `version` that is a whole number of
  at least 1 (`NoVersion`), or of a version newer than 1
  (`NewerVersion`). Version 1 is the first, so no older one exists to
  migrate.
- **A missing setting or section** keeps its default, quietly.
- **A setting of the wrong type or out of its range** keeps its default,
  with a warning (`WarningKind::Invalid`, which says what it takes). So
  does each setting of a section that is not an object.
- **A slot that is not a binding** keeps the default's binding in that
  slot; an action whose value is not an array of at most 4 keeps all its
  defaults.
- **A member that is not a setting**, at the top, in a section or in
  `deadzones`, is a warning (`Unknown`), and is kept; so are the bindings
  of an action the defaults do not have (`UnknownAction`).
- **A log target** that is not a module path, or whose level is not a
  level's name, is left out (`LeftOut`). The reader reads the first 1,024
  members of `log.targets` (`MAX_TARGETS`) and leaves out the rest, with
  one warning for all of them that gives their count (`TooManyTargets`):
  written back one to a line, a file of 1 MiB of short targets, about
  81,000, took about 1.7 MB, more than the reader takes, while 1,024
  targets of 256 bytes take 281,604 bytes (M11.8).

Warnings name the member, as in `input.bindings.move[1]`, with control
characters escaped, so that a name from the file cannot forge a log line,
and a name past 64 characters cut, then `…`.

The writer writes the settings over the source's tree: each setting
replaces its member where it is, a missing one goes at the end of its
object, and every member it does not know stays where it was. A member of
a known setting that held something wrong is written over. Comments are
not in the tree, so the file's own are lost; the writer starts the file
with its header comment. Written one member to a line, a file grows: one
that keeping the source's members would take over 1 MiB, which the reader
refuses, is written from the settings alone. The settings alone stay
under 1 MiB, since the reader takes at most 1,024 log targets, unless the
bindings of the game's own actions take more than about 767 KB. A file
read and written over itself is the same text.

- **Test vectors:** `crates/codec/tests/settings/`, written by hand and
  read by `crates/codec/tests/settings.rs`: every setting away from its
  default, with comments and trailing commas (`every_setting.jsonc`); the
  exact text the writer writes for those settings (`written.jsonc`), which
  pins the format; one setting of each kind the reader does not take, and
  members it keeps (`fallbacks.jsonc`); and a newer game's file
  (`version_2.jsonc`). The unit tests in `src/settings.rs` check each
  fallback rule, each kind of binding refused, and what the writer keeps.
- **Fuzz target:** `settings`, with seeds in `fuzz/corpus/settings/`: the
  three hand-written files and a minimal one. It reads each input over a
  game's defaults of two actions, and asserts what the facade relies on,
  since it applies the settings without checking them again: every
  setting in its range, the defaults' actions alone with no trigger's
  negative half, each log target a module path; and the file written over
  its source reads back as the same settings, with warnings only of what
  it keeps without knowing, and is written again as the same text. A run
  of 120 s with the default seed tried 18,760,640 inputs (M9.3).

### The cook's report (documented, tested)

`nadir_codec::cook_report` is the format that `nadir-cook --report` writes
in place of its lines for people, and that the studio reads to show
each cook job's state (M12.3). Built in M12.2 as described here
(ADR-0109). It is one JSON object a line (a format often called JSON
Lines): the cook writes each line when it has something to say, and a
reader can act on each line as it comes, which a watching cook needs.
`write(&record)` makes a line, and `read(line, limits)` checks one and
reads it back.

```text
{"type":"report","version":1,"cook":"nadir-cook 0.5.0"}
{"type":"start","run":"cook"}
{"type":"failed","path":"data/prefabs/Gem.jsonc","message":"`data/prefabs/gem.jsonc`: JSON error at line 4, column 3: …"}
{"type":"job","name":"atlas/sprites","kind":"atlas","state":"fresh","inputs":[{"path":"sprites/Gem.png","role":"image"}]}
{"type":"job","name":"data/prefabs/gem","kind":"data","state":"failed","inputs":[{"path":"data/prefabs/Gem.jsonc","role":"prefab"}]}
{"type":"skipped","path":"Read Me.txt","reason":"no pipeline cooks it yet"}
{"type":"end","ok":false}
```

- **The records:** one `report` line first, with the format's `version`
  (1) and the `cook` that wrote it. Then each run, a cook or a check, is
  a `start` (`run`: `cook` or `check`), at most one `failed` (`path`, a
  path or `null`, and `message`), its jobs, the files it did not cook
  (`skipped`: `path` and `reason`), its warnings (`warning`: `message`),
  and an `end` (`ok`: whether it succeeded). A watching cook writes a run
  for each change, under the one `report` line.
- **A job** is its `name` (`atlas/<group>`, `audio/<path>`,
  `data/<path>`, `ldtk/<path>`), its `kind` (`atlas`, `sound`, `data`,
  `levels`), its `state` (`fresh`: up to date; `cooked`; `stale`: a check
  found it not up to date; `failed`: the run failed on its file, or on one
  it reads), and its `inputs`: each source file it reads, as found, with its
  `role`: `image`, `sheet` (an Aseprite export's), `export`, `font`,
  `page` (a font's), `sidecar`, `group` (a folder's `atlas.jsonc`),
  `sound`, `music`, `data`, `prefab`, `project`, `level` (an LDtk level
  file) or `tileset`. A `sidecar` is a file of settings, or, for a table's
  job, the table's schema and each table it refers to with its schema.
- **Paths:** each `path`, and each job's name, is below the cook's source
  folder, with `/` between its parts, none of them empty or ending in `.`
  or a space (which Windows drops, so `.. ` would be `..`), and none
  holding a `\`, a `:` or a control character (`cook_report::is_path`).
  Joined to the source folder, such a path stays inside it on every
  system. Asset paths are all such paths; a file the cook does not cook
  may have any name, and one the report cannot hold is given as a
  `warning` in place of its `skipped` line.
- **The writer** writes compact JSON, `type` first and the members in the
  order above, so the same record always gives the same line. It refuses
  what the reader would refuse: a version of 0 or newer than its own, and
  a path that `is_path` refuses.
- **The reader** takes the subset below, and refuses anything else with
  `CodecError::CookReport`, naming the member (`inputs[2].role`) and what
  is wrong:
  - a line of at most 16 MiB (`cook_report::MAX_LINE_BYTES`), checked
    before it is parsed, ending in `\n`, `\r\n` or neither;
  - JSON within the `Limits` given, by the JSON reader above, so JSONC's
    comments and trailing commas are taken too, and members in any order;
  - one object, whose `type` names a record, with each of the record's
    members and no other, each of its type, and each name one of those
    above;
  - a `version` from 1 to `cook_report::VERSION`: a newer one is
    `NewerVersion`, so a reader stops rather than misread a format that
    changed, and one below 1 is `BadVersion`.
- **Test vectors:** `crates/codec/tests/cook_report/watch.jsonl`, written
  by hand and read by `crates/codec/tests/cook_report.rs`: a watch of
  three runs, a cook, a cook that failed and a check that failed, with
  every record, kind, state and role, a message with quotes, a tab and a
  backslash, and a `failed` with no path. The tests check each line
  against `write`'s, and each refusal by its member and kind.
- **Fuzz target:** `cook_report`, with seeds in `fuzz/corpus/cook_report/`:
  that watch, a check's run in `\r\n` lines, a run in JSONC with members
  out of order, and lines the reader refuses, one for each reason. It
  reads each line of the input, and the whole input as one, and asserts
  what the studio relies on: every path and job's name one that
  `is_path` takes, the version in range, and each record written back as
  one line that reads as the same record and is written again the same.
  A run of 60 s with the default seed tried 1,317,679 inputs (M12.2).

### The diagnostics channel (documented, tested)

`nadir_codec::diagnostics` is the format of the lines that cross between
a game built with the facade's `diagnostics` feature, run as a demo, and
the studio that runs it. The game writes its log, the faults its checks
find and its metrics on its standard output, and the studio writes what
it wants sent on the game's standard input. Built in M12.7 as described
here (ADR-0113, the diagnostics channel is lines of JSON in nadir-codec);
the game's side is the facade's, built in M12.8 (`docs/01-architecture.md`,
"Demo builds: the `diagnostics` feature"), and the studio's is its Demo
page, built in M12.9 (`docs/subsystems/studio.md`, "The demo"). Like the
cook's report, it is one JSON object a line, so each side acts on each
line as it comes. `write(&record)` and `write_control(&control)` make a
line; `read(line, limits)` and `read_control(line, limits)` check one and
read it back.

The game writes:

```text
{"type":"diagnostics","version":1,"game":"Sandbox","engine":"nadir 0.5.0"}
{"type":"log","tick":0,"level":"info","target":"nadir::app","message":"the window is open"}
{"type":"finding","tick":312,"category":"hierarchy","check":"parent_loop","level":"error","entity":{"index":7,"generation":1,"save_id":null},"count":2,"message":"its parents loop"}
{"type":"metrics","tick":360,"frames":60,"ticks":60,"frame_us_mean":16650,"frame_us_max":17012,"tick_us_mean":412,"tick_us_max":980,"entities":214,"draw_calls":9,"sprites":180,"voices":3,"allocations":0,"allocations_max":0}
{"type":"dropped","total":12}
```

The studio writes:

```text
{"type":"studio","version":1,"studio":"nadir-studio 0.5.0"}
{"type":"category","name":"timing","on":true,"level":"warn"}
{"type":"check","name":"frame_hitch","on":false}
{"type":"log","target":null,"level":"debug"}
{"type":"log","target":"nadir_render","level":null}
```

- **The game's records:** one `diagnostics` line first, with the
  format's `version` (1), the `game`'s title and the `engine` it is built
  with. Then, as they happen:
  - `log`: a record of the game's log, its `tick` (the ticks run when it
    was written), `level`, `target` (the module that logged it) and
    `message`;
  - `finding`: the faults one check found in a second (ADR-0113: a check
    sends at most one record a second), the `tick` of the first, the
    check's `category` and `check` name, its `level`, the first fault's
    `entity` (`null`, or its `index`, `generation` and `save_id`, which
    is `null` when it has no `SaveId`), how many it found (`count`) and
    the first's `message`;
  - `metrics`: a second's `frames` and `ticks`, the mean and longest
    frame and tick in microseconds (`frame_us_mean`, `frame_us_max`,
    `tick_us_mean`, `tick_us_max`), the `entities` alive, the last
    frame's `draw_calls` and `sprites`, the `voices` sounding, and the
    second's heap `allocations` and those of its frame that made the most
    (`allocations_max`), with the `tick` at its end;
  - `dropped`: how many records the game has dropped since it started
    (`total`), because the studio read too slowly.
- **The studio's records:** one `studio` line first, with the `version`
  and the `studio` that writes it. Then each line changes one setting:
  `category` turns a category's checks on or off (`on`) and sets the
  least severe `level` of finding it sends; `check` turns one check on or
  off by its `name`; and `log` sets the log's `level` for every target
  without one of its own (`target` `null`), or one `target`'s, or with a
  `level` of `null` drops that target's own.
- **Names:** a `category` is `runtime`, `hierarchy`, `assets`, `timing`,
  `audio`, `paths` or `game`; a finding's `level` is `error`, `warn` or
  `info`, most severe first. A log's `level` is named as the settings file
  names it (`error` to `trace`), and its `target` is a module path the
  settings file takes (`settings::is_module_path`). A check's name is 1 to
  64 bytes of ASCII lowercase letters, digits and `_`, the first a letter
  (`diagnostics::is_name`).
- **Whole numbers:** `count` and `generation` from 1, and `frames`,
  `ticks`, `entities`, `draw_calls`, `sprites`, `voices` and `index` from
  0, up to 4,294,967,295 (`u32::MAX`); `total` from 1, and `tick`, the
  microseconds, the allocations and `save_id` from 0, up to 2^63 − 1
  (`diagnostics::MAX_WHOLE`), the largest whole number the JSON reader
  keeps. A number written with a fraction or an exponent is not a whole
  number.
- **Text:** a label (`game`, `engine`, `studio`) of at most 256 bytes,
  and a `message` of at most 8 KiB. The JSON writer escapes no character
  into more than six bytes, so every record within these limits fits the
  line's limit of 64 KiB, and the writer refuses no record for its length
  alone.
- **The writers** write compact JSON, `type` first and the members in the
  order above, so the same record always gives the same line. They refuse
  what the readers would refuse: a version of 0 or newer than their own,
  a text past its limit, a check's name or a target the format does not
  take, and a number past 2^63 − 1.
- **The readers** take the subset above, and refuse anything else with
  `CodecError::Diagnostics`, naming the member (`entity.generation`) and
  what is wrong:
  - a line of at most 64 KiB (`diagnostics::MAX_LINE_BYTES`), checked
    before it is parsed, ending in `\n`, `\r\n` or neither;
  - JSON within the `Limits` given, by the JSON reader above, so JSONC's
    comments and trailing commas are taken too, and members in any order;
  - one object, whose `type` names one of its side's records, with each
    of the record's members and no other, each of its type and within its
    range or limit; a game's line is not a studio's, and the other way
    round;
  - a `version` from 1 to `diagnostics::VERSION`: a newer one is
    `NewerVersion`, so a reader stops rather than misread a format that
    changed, and one below 1 is `BadVersion`.
  - Which record comes first, and in what order the rest come, is for the
    side that reads them to check.
- **Test vectors:** `crates/codec/tests/diagnostics/session.jsonl` and
  `control.jsonl`, written by hand and read by
  `crates/codec/tests/diagnostics.rs`: a game's session with every
  record, every category, every finding's level and every log level, an
  entity with and without a `SaveId`, and the edges of the numbers'
  ranges; and a studio's settings with every category and every kind of
  log setting. The tests check each line against its writer's, each
  member left out, of the wrong type, outside its range, or past its
  limit, by its member and kind, and the longest records against the
  line's limit.
- **Fuzz target:** `diagnostics`, with seeds in
  `fuzz/corpus/diagnostics/`: the two vectors, records in JSONC with
  members out of order and `\r\n` lines, and lines both readers refuse,
  one for each pair of reasons. It reads each line of the input, and the
  whole input as one, with both readers, and asserts what the game and
  the studio rely on: the version in range, every check's name and target
  one the format takes, every text within its limit, and each record
  written back as one line within the limit that reads as the same record
  and is written again the same.
  A run of 60 s with the default seed tried 743,148 inputs (M12.7).

## `nadir-assets`

### Handles and storage

As built in M3.2 and M5.3 (ADR-0030): loading on worker threads from a
`Source`, finalizing on the main thread within a frame budget, and freeing
by scope. As built in M5.15 (ADR-0042): reloading behind a handle, and the
watcher (below, "Hot reload (dev)").

```rust
pub use nadir_core::Handle;                 // { id: GenIndex, marker: PhantomData<fn() -> T> }: Copy, Eq, Hash
pub struct Assets<T> { arena: GenArena<Entry<T>>, by_path, pending: Vec<Handle<T>>, /* result channel, released, reloading, swapped */ }
struct Entry<T> { path: String, scopes, slot: Slot<T>, reads: u64, landed: u64, reloaded: Option<Read<T>> }
type Read<T> = (Result<T::Decoded, AssetError>, Permit);   // M11.10: the read and its place among the workers' reads
enum Slot<T> { Decoding, Pending(Read<T>), Loaded(T), Failed { error: AssetError, placeholder: Option<T> }, Finalizing }
pub enum LoadState { Loading, Loaded, Failed }   // Loading: decoding, or waiting to be finalized
pub enum OnFailure { Placeholder, Nothing }
pub enum Scope { Global, Level, Transient, Group(u16) }   // #[non_exhaustive]; Group since M18.4 (ADR-0144)

impl AssetServer {
    pub fn new(root: impl Into<PathBuf>, on_failure: OnFailure) -> Self;          // a LooseSource
    pub fn with_source(source: impl Source + 'static, on_failure: OnFailure) -> Self;
    pub fn load<T: Asset>(&mut self, path: &str) -> Handle<T>;                    // load_in(path, Scope::Global)
    pub fn load_in<T: Asset>(&mut self, path: &str, scope: Scope) -> Handle<T>;   // dedups by path; queues the read
    pub fn load_now<T: Asset>(&mut self, path: &str, ctx: &mut FinalizeCtx<'_>) -> Result<Handle<T>, AssetError>;  // load_now_in(.., Global, ..)
    pub fn load_now_in<T: Asset>(&mut self, path: &str, scope: Scope, ctx: &mut FinalizeCtx<'_>) -> Result<Handle<T>, AssetError>; // M5.5: made before it returns
    pub fn unload_scope(&mut self, scope: Scope) -> usize;                        // how many went
    pub fn get<T: Asset>(&self, h: Handle<T>) -> Option<&T>;        // loaded, or a failed one's placeholder
    pub fn state<T: Asset>(&self, h: Handle<T>) -> Option<LoadState>;  // None: nothing under that handle
    pub fn error<T: Asset>(&self, h: Handle<T>) -> Option<&AssetError>;
    pub fn path<T: Asset>(&self, h: Handle<T>) -> Option<&str>;
    pub fn assets<T: Asset>(&self) -> Option<&Assets<T>>;
    pub fn has_pending(&self) -> bool;                             // loads or reloads out, or assets to free
    pub fn set_finish_budget(&mut self, budget: Duration);         // 2 ms unless set
    pub fn read_ahead(&self) -> usize;                             // M11.10: files the workers hold at once; twice the workers unless set
    pub fn set_read_ahead(&mut self, files: usize);                // 1 at least
    pub fn finish_completed_loads(&mut self, ctx: &mut FinalizeCtx<'_>); // main thread, once a frame; never waits
    pub fn finish_all_loads(&mut self, ctx: &mut FinalizeCtx<'_>);       // waits for every load: tools, tests, offscreen frames
    pub fn reload(&mut self, path: &str) -> usize;                 // M5.15: each type at the path; how many
    pub fn reload_all(&mut self) -> usize;                         // M7.11: every asset's file, as reload; how many
    pub fn start_watcher(&mut self) -> std::io::Result<()>;        // M5.15: the thread nadir-assets-watch
    pub fn reload_changed(&mut self) -> usize;                     // M5.15: once a frame; allocates nothing when nothing changed
    pub fn drain_swapped<T: Asset>(&mut self) -> impl Iterator<Item = Handle<T>> + '_; // M5.15: the handles a reload swapped
}

pub trait Asset: Sized + Send + Sync + 'static {                  // Sync since M16.4: threads may share the server
    type Decoded: Send + 'static;                                  // made on a worker
    const EXTENSIONS: &'static [&'static str];
    fn decode(bytes: &[u8], ctx: &DecodeCtx<'_>) -> Result<Self::Decoded, AssetError>;
    fn finalize(decoded: Self::Decoded, ctx: &mut FinalizeCtx<'_>) -> Result<Self, AssetError>; // main thread (GPU upload)
    fn placeholder(ctx: &mut FinalizeCtx<'_>) -> Result<Self, AssetError>;   // default: NoPlaceholder
    fn release(self, ctx: &mut FinalizeCtx<'_>) -> Result<(), AssetError>;  // default: drop; a texture destroys itself
}

pub struct DecodeCtx<'a> { /* path, limits */ }
pub struct FinalizeCtx<'a> { /* up to 4 `&mut dyn Any` resources, by type: no allocation */ }
```

- **Workers:**
  - Each server starts `clamp(cores − 2, 1, 4)` threads, `nadir-assets-N`,
    which take jobs from one queue. That leaves the main thread a core and
    one to spare, so that no other thread takes the main thread's core
    while assets load. A job reads the file through the
    server's `Source` and decodes it, and sends the result on its asset
    type's channel.
  - A panic while reading or decoding fails that asset alone, as
    `Invalid("reading or decoding it panicked")`.
  - With no thread started, jobs run on the thread that asks for the load.
  - Dropping the server drops the jobs still queued and waits for those
    running.
  - **Read-ahead** (M11.10, ADR-0103): the workers hold at most
    `read_ahead()` files at once, being read, being decoded, or decoded
    and waiting to be made: twice the workers unless `set_read_ahead`
    changes it, and 1 at least. A worker takes a place before it reads a
    job's file, and the result keeps it until the main thread makes the
    asset, or drops the result (a later read's, an unloaded asset's), so
    a main thread that stops finishing holds at most that many decoded
    assets, reloads among them: at 256 MiB a file, 2 GiB with four
    workers. A worker waits only once it has a job, so an idle one holds
    no place.
  - While `finish_all_loads` or `load_now` waits for a worker, the workers
    read past the limit: the file waited for may be queued behind others
    that hold every place until they are made. Dropping the server lets a
    worker that waits for a place go, and drops its job.
  - A finish makes at most `read_ahead()` of the files the workers read,
    so many small files load over more frames: on an i7-11800H under
    Linux, in release, the load storm's 1,000 images of 64 × 64 pixels
    took 125 frames and 138–144 ms with a read-ahead of 8, against 5–8
    frames and 7.5–11.3 ms with none, while its slowest finish fell from
    0.77–1.56 ms to 0.09–0.21 ms (2026-12-09). A game can raise it behind a
    loading screen.
- **Loading:**
  - `load` gives the same handle for the same path, whatever happened to
    its load, until every scope it was loaded in is unloaded. Otherwise it
    checks the path and queues the job: it never reads, so it never
    waits. A path that fails the check fails with no job.
  - `finish_completed_loads` takes the workers' results and frees the
    assets of unloaded scopes, all of them, outside the budget. It then
    makes decoded assets until the budget runs out, and makes one at least
    each call. An asset stays `Loading` until then.
  - Each type's assets are made in the order they were loaded, passing
    over those still decoding, so a later load can be made first. The
    types share the budget and take turns at going first, so one type's
    backlog cannot hold another's back for long.
  - `load_now` (M5.5, ADR-0033) gives the handle `load_in` would, and
    makes the asset before it returns: a new path is read and decoded on
    the calling thread; one a worker is decoding is waited for, and one
    waiting to be made is made now. It makes and frees nothing else, and
    spends no budget. It is for the data a game needs before its first
    tick, such as an atlas's regions: its context must hold whatever
    `finalize` needs, a failure is final, and before the window opens
    there is no GPU device, so only assets that need none can be made then.
    On a failure it returns the error; `load` of the path gives the failed
    handle, with its placeholder if shown.
  - `finish_all_loads` waits for every job and makes every asset, with no
    budget: type by type, in the order of each type's first load, and each
    type's in load order, so the same loads are made in the same order on
    every run.
  - A failure shows only when it is finished, and is logged with the path:
    a missing file is `NotFound`.
  - The facade finishes within the budget after each window frame, and
    waits for every load after each offscreen frame (`App::offscreen`), so
    that recordings are the same on every run. A headless run finishes
    nothing, so tick systems must not depend on load state (ADR-0025).
- **Paths (`AssetPath`):**
  - ASCII letters are lowercased.
  - The rest is checked as one byte grammar on every system: `/` between
    parts, no empty, `.` or `..` part, and no part ending in a dot or a
    space or named like a Windows device.
  - No control character, `\`, `:` or `*?"<>|` is allowed, and a path is
    at most 1,024 bytes. A path that fails is refused, not repaired.
  - The last part must end in one of `T::EXTENSIONS`.
- **`FinalizeCtx`** holds the resources `finalize` and `release` need, by
  type, such as render's `gfx::Device`. A missing one is
  `AssetError::MissingContext`.
- **`AssetError`** holds no path: the server logs each failure with its
  path. Its variants are `BadPath`, `Extension`, `NotFound`, `Read`,
  `Decode(CodecError)`, `Invalid(String)` (an asset type's own reason),
  `MissingContext` and `NoPlaceholder`.
- **Reference handling:** handles are plain IDs; there is no reference
  counting.
  - An asset belongs to every scope (global, level, transient, or that of a
    group of entities) it was loaded in, and lives until all of them are
    unloaded. `load` loads in the global scope.
  - `unload_scope` removes the assets it leaves in no scope. Their handles
    stop resolving at once. The next finish frees each with
    `Asset::release`, and each failed one's placeholder too. One still
    decoding is dropped when its result comes.
  - Levels declare their asset list. Unloading a level frees every asset
    scoped to it that no other scope also holds.
  - The main level's scope is `Level`. The facade loads the level of each other
    group of entities in `Scope::Group(n)` (M18.4; `ecs.md`, "Groups"). So as a
    battle ends, its arena's assets go, and the map's stay.
  - The facade's `Clips` and `TileLayers` are not assets (ADR-0023,
    ADR-0024): `load_level` removes a level's own (M5.10).
  - This is explicit, predictable, and has no hidden `Drop` cost.
- **Placeholders in dev:**
  - The server's `OnFailure::Placeholder` shows them. It is a runtime
    setting, which the facade picks under its `dev` feature. The user chose
    this on 2026-10-19.
  - A failed texture becomes a magenta/black 8×8 checker. Its state stays
    `Failed`, and `get` gives the placeholder.
  - A failed sound becomes a frame of silence, which plays as silence, and
    a failed music track a QOA frame of silence, which the music fades to
    (nadir-audio's `Sound` and `Music`, M6.7, ADR-0050).
  - Failures log with the path and the error.
- **Release:** a missing level file or prefab is an error from `load_level`
  (a `LevelError`, M5.10), and a missing texture a hard error with a dialog
  in M9.1's loading state (ADR-0038): a texture of the level that failed,
  of its tile sets, atlases or entities' sprites, ends `App::run` with
  `Error::Level` once the level's loads are done (ADR-0067). Elsewhere, with
  `OnFailure::Nothing`, it is `Failed` and logged.

### Virtual file system

```rust
pub trait Source: Send + Sync {
    fn read(&self, path: &AssetPath) -> Result<Vec<u8>, AssetError>;      // NotFound, Read, or Decode (a damaged pack entry)
    fn modified(&self, path: &AssetPath) -> Option<std::time::SystemTime> { None }  // loose files tell
}
```

- **`LooseSource`** reads files under a root directory: in development,
  `target/cooked/`. It stays in every build (ADR-0041). It reads regular
  files alone: a folder is refused as `Read(IsADirectory)`, and a FIFO, a
  socket or a device as `Read(InvalidInput)`, before it is opened, since
  opening a FIFO waits for a writer. A file larger than
  `Limits::default().max_decoded_bytes` (256 MiB, the most a pack's entry
  stores) is refused as `Read(FileTooLarge)` before it is read, and the
  read takes at most one byte past that, so a file that grows after the
  check is refused too (M11.8).
- **Which the engine reads** (M5.13, ADR-0041): `App::new` reads
  `<Config::assets>/game.kpak` through a `PackSource` in builds without
  `dev`, and the loose files when there is no pack there
  (`PackSource::open` gives `NotFound`); with `dev` it reads the loose
  files, which hot reload watches (M5.17). A pack that is there but does
  not open (`Read`, or `Decode` for one the reader refuses) is logged, and
  every load then fails with that error, rather than reading loose files
  that may not be its cook's. The release files and the demo page's
  download ship `assets/game.kpak` alone.
- **`PackSource`** reads the cook's pack, `game.kpak`
  (`PackSource::FILE_NAME`), through `nadir_codec::kpak`. As built in
  M5.12 (ADR-0041):
  - `PackSource::open(path)` opens a regular file alone, as
    `LooseSource` does: a folder is refused as `Read(IsADirectory)`, and a
    FIFO, a socket or a device as `Read(InvalidInput)`, before it is
    opened (M11.8). It reads the header and the TOC, within the game's
    `Limits`, and keeps the file open: `NotFound` with nothing there,
    `Read` for one that cannot be read, `Decode` with the codec's
    `CodecError::Kpak` for one the reader refuses.
  - `read` finds the entry by a binary search of the TOC, then, holding
    the file's mutex, seeks to it and reads its stored bytes alone; the
    CRC check and the decompression run after the lock is let go, so the
    workers decode at once. A path not in the pack is `NotFound`; a pack
    cut short since it was opened is `Read`; a damaged entry is
    `Decode(Kpak { kind: Damaged { name, .. }, .. })`, naming its path.
  - `modified` is `None`: a pack cannot tell when a file changed.
- **Paths are normalized** as `AssetPath`s, above: lowercase, forward
  slashes, no `..`. The cook tool rejects source paths that differ only in
  case, so Windows/macOS (case-insensitive) and Linux (case-sensitive)
  behave the same.

#### Mounts

Not built: M21.1 will build them, with the decision record on mods that
ADR-0087 calls for (ADR-0105; `docs/space-fleet-games.md`, G19). Mods are
made entirely of Lunite files, with the art and sound the cook builds
for them.

- The file system will be a stack: the base pack first, then each enabled
  mod, as a pack built by the same cook or, in development, a loose
  folder, in load order. A read takes the highest source that has the
  path.
- A mod's paths can't leave it (asset paths have no `..`), and a damaged
  mod pack fails alone, naming the mod.
- Which files a release build reads from outside its pack, which ADR-0041
  limits to the pack today, is the record's to settle.

### Pack file `.kpak` (version 1)

Numbers are little-endian; ADR-0041 filled in what the TOC's and the
entries' CRCs cover, the string table and where the TOC ends. Read by
`nadir_codec::kpak` (M5.11, above).

```
header (32 bytes):
  magic "KPAK" | version u16 (1) | flags u16 | entry_count u32 | toc_offset u64 | toc_size u32 | toc_crc32 u32 | reserved u32 (0)
data region: entries, each 16-byte aligned, identical blobs stored once (dedup by their bytes)
toc (toc_size bytes at toc_offset, a multiple of 16, to the end of the file; toc_crc32 is their CRC-32):
  entries, sorted by path_hash for binary search, none twice:
    path_hash u64 (fnv1a64 of normalized path) | offset u64 | stored_size u32 | raw_size u32 | codec u8 (0 none, 1 klz) | reserved [u8;3] (0) | crc32 u32 (of the stored bytes)
  string table, if flags bit 0: for each entry in TOC order, its path's length u16 and its bytes
```

- Hash collisions between distinct paths are detected at cook time, which
  fails the build: `CookError::OutputCollision`, whose message says so.
- **The writer** (`tools/cook/src/kpak.rs`, M5.12): every cook writes
  `OUT/game.kpak` of the outputs its cache lists, after the stale files
  are removed and before the cache is written. The files are laid out in
  path order, each at a multiple of 16, one of the same bytes as an
  earlier one stored once with it; each is KLZ when that is smaller, and
  stored as it is otherwise; the TOC and its string table follow, in order
  of the paths' hashes. The pack is read back with `nadir_codec::kpak` and
  the game's `Limits`, every entry decompressed, before it is written, and
  it is written only when its bytes change, so that a cook that changes
  nothing leaves it as it was. A file larger than the game reads, more
  files than it reads, or a TOC larger, is `CookError::Encode`, as is a
  pack the reader refuses; a path longer than 65,535 bytes is
  `CookError::BadPath`. When M5.12 was built, the sandbox's six cooked
  files, 19,030 bytes, packed into 5,304, each smaller as KLZ. At version
  0.4, with its sounds and its level cooked too, its 10 files, 721,558
  bytes, pack into 697,109, 3% smaller: most of those bytes are sound,
  which KLZ barely shrinks.
- At runtime, each read of an entry checks the CRC-32 of its stored bytes
  before it decompresses them. A mismatch is a corruption error naming the
  path, from the string table, which the cook always writes (ADR-0041), or
  the entry's index in a pack without one.

### Hot reload (dev)

Built in four tasks (ADR-0042): M5.14, the cook's side, M5.15
(nadir-assets), M5.16 (nadir-render) and M5.17, the game's side, in the
facade (ADR-0043).

- **The cook's side** (M5.14; moved into the cook in M12.2, ADR-0109):
  `nadir-cook --watch [--force] SOURCE OUT` cooks, `--force` for that
  first cook alone, and `cargo xtask cook --watch [--force]` runs it,
  built in release, on `assets/` and `target/cooked/`. It then looks below
  the source folder every 100 ms at what the cook's walk sees: files,
  folders, and links, not followed, with names starting with `.` left
  out; a file or a link by its time of change and its length, compared
  for equality. What cannot be read is marked so, and the next look
  tells; only the source folder itself must be read. Once something
  changed, and nothing more by the next look, it cooks again in its own
  process, and prints how long the cook took and how long since the
  change was seen; with `--report`, each cook is a run of the report. A
  cook that fails is printed, and the watch goes on. A file still being
  written when two looks in a row see it is cooked as it was, which can
  fail, and is cooked again once it changes. A change to the cook's own
  code needs the watch started again. The engine never links the cook
  tool, which keeps the layering clean.
- **What the cook writes:** an output only when its bytes change, and an
  atlas group's pages before the atlas file and the fonts' files that name
  them (below, "Incremental cache"), so that a game watching times
  of change reloads only what changed, in an order it can read. On the
  sandbox's assets, an edit is cooked 0.15 to 0.20 s after it is saved: a
  prefab's comment, which rewrites the cache alone, and a sprite's pixel,
  its page, the cache and the pack.
- **The game's watcher** (M5.15): a thread polls the times of change of
  the loaded loose cooked files every 250 ms, through `Source::modified`,
  and hands the changed paths to the main thread. It is nadir-assets',
  compiled in every build, and the facade starts it under `dev`, in
  `App::new` (M5.17).
  As built:
  - `AssetServer::start_watcher` starts the thread, `nadir-assets-watch`;
    starting it again does nothing, and dropping the server stops it.
  - A path is watched from just before its file is first read: each read
    of a watched path, by a worker or `load_now`, a load's or a reload's,
    takes its time of change before reading if no look and no read has, so
    a change made after the first read is seen at the next look, if it
    gives the file a new time of change. On a system that keeps coarse
    times, two writes within one tick of its clock look like one. Paths
    loaded before the watcher started are watched from its first look. A
    path stays watched until no asset of any type is at it
    (`unload_scope`). Every ask of the source is made with the paths'
    lock let go, so a load never waits for one, and a panic in it tells
    nothing.
  - A look copies the watched paths, with what was seen of each, into a
    buffer it keeps, asks the source, and then, under the lock, sends each
    path whose time is not the one seen before, on a channel; a missing
    file is a time of `None`, so one that appears or goes is a change too.
    A path whose `seen` changed since the copy, as a read took its time, is
    left for the next look. A path is sent once until the main thread
    receives it, however often it changes meanwhile. A stopping watcher
    ends a look before its next ask. The buffer grows only when more paths
    are watched; a `LooseSource` still makes each file's full path, each
    look.
  - `AssetServer::reload_changed`, once a frame on the main thread, reloads
    each path received, and allocates nothing when nothing changed.
- **Reload** (M5.15) swaps the data behind an existing handle, so
  references stay valid. GPU textures are re-uploaded in `finalize`. A
  reload that fails keeps the value it had. As built:
  - `AssetServer::reload(path)` queues a read of the file for each type
    with an asset at the path, and returns how many; a path that failed
    its type's check has no file to read again. `reload_all` does so for
    every asset (M7.11, the debug console's `reload`).
  - Each entry numbers its reads. A result older than one already back is
    dropped: up to four workers read at once, so two reloads can finish
    out of order, and the later read's value is the one that stays. A
    reload of an asset still loading lands as its first value.
  - The read waits in the entry's own reload state, `reloaded`, while the
    asset keeps its value and its `LoadState`; a list of the reloading
    handles keeps it apart from the pending loads, and
    `AssetServer::has_pending` is true until it is made.
  - A finish makes it after its type's pending loads, within the same
    budget, and swaps it in; the value it replaces, or a failed asset's placeholder, is
    released with `Asset::release` then, once, and the swap is logged. A
    reload that fails to read, decode or make is logged with its path, and
    the asset keeps its value: a failed asset stays failed. An asset
    unloaded while it reloads is dropped, as a load is.
  - `AssetServer::drain_swapped::<T>()` gives the handles of type `T` that
    a reload was swapped in for since the last call, each once, so that a
    game can find again what it copied out of them (M5.17).
- **Shaders and textures** (M5.16, M5.17): nadir-render rebuilds a program
  from sources it is given (`Renderer::reload_program`), keeping the one
  it had when they do not compile or do not match its interface, and draws
  a texture reloaded behind its handle from the next frame, with no change
  of its own (`docs/subsystems/render.md`, "Reloading"). Under `dev` the
  facade reads render's shader files as they change, and hands them over
  (M5.17).
- **The game's side** (M5.17, ADR-0043), in the facade, under `dev`:
  `App::new` starts the asset watcher, so that the files the game's setup
  reads are watched from before they are read, and `App::run`, where there
  is a device, starts the hot reload and its shader watcher, a thread,
  `nadir-shader-watch`, that looks at the times of change of render's
  shader files (`SHADER_DIR`) every 250 ms. After each drawn frame:
  - it takes the atlases, prefabs and level files a reload swapped in
    (`drain_swapped`). An atlas's clips are replaced in place by name,
    under the handles they had (`Clips::reload_atlas`): a clip the atlas
    no longer has stays as it was, with a warning, and an animator plays
    on from its time, a finished clip that plays once holding the new last
    frame. The atlas is the one of its pages, or of one of them when it
    gains or loses a page, and a page it gains is loaded in
    `Scope::Global`, as the game and a level may share it. A prefab's new
    file replaces it in the `PrefabLibrary`, under its name, and the bases
    it now extends are loaded and checked; one naming another prefab is
    refused, and the prefab stays as it was;
  - it takes the UI styles a reload swapped in (`UiTheme`, M15.4), and
    once no load or reload is pending, so that the rest of the same cook
    is in, loads the font, the atlas and the pages each names now, in
    `Scope::Global`. A style that cannot be drawn with them, as one whose
    atlas lacks a sprite, is logged as an error with the reason, and
    `UiTheme::style` gives `None`, on which a game keeps its last style;
  - once an atlas, a prefab (one the library has not read too, as one a
    level could not load before it was cooked) or the current level's
    file was swapped, and no load or reload is pending, it makes the
    current level again behind its handles (since M18.4, the level of each
    group; after a level's own file, that one alone): no scope is unloaded, its
    tile layers keep their handles, its atlases' clips are held again
    before the last hold goes, and its entities are spawned anew, with new
    ids. A level that cannot be made again stays as it was. A cook whose
    files straddle a look of the watcher makes it twice, the first time
    maybe refused with half the cook's files, and logged. Before a level's
    prefabs are read, by a load or a reload, those whose files are no
    longer loaded, as after the last load unloaded `Scope::Level`, are
    removed from the library (`PrefabLibrary::remove`), so that they are
    read, and watched, again;
  - it rebuilds each program whose files changed, from its files as they
    are (`Renderer::reload_program`), or logs why not and keeps the last.
    The renderer was built from the sources compiled in, and the watcher
    starts from the files' times when the loop starts, so a shader edited
    before then is seen at its next save;
  - it hands the paths the watcher saw change to the asset server
    (`reload_changed`), whose workers read them for the next frames'
    finishes.
  - A texture needs nothing: the renderer looks its handle up each frame.
    Each reload is logged with its time: the server's swap, the clips
    found again, the prefab, the level and how long it took to make, the
    shaders and how long they took to build, and, once all are made, how
    long since the watcher handed them over. With nothing changed, a
    frame allocates nothing (the facade's count).
  - `App::offscreen` and `App::update` never reload, so recordings and
    captures do not change; nor does a build without `dev`. What the game
    copied out of an asset outside these, such as the sandbox's `Sprites`
    for its stress scenes, and the entities it spawned of prefabs itself,
    stay as they were. Under `dev` the facade takes the swapped atlases,
    prefabs and levels from `drain_swapped`, so the game does not see
    them there.
  - Measured on the sandbox, from the save of a source to the game's log
    line of its reload, which the next frame draws: 0.05 to 0.43 s for a
    sprite's pixels, an Aseprite export's tags, a prefab, the LDtk level
    and a shader, the level slowest (M5.17's notes in `docs/roadmap.md`).

## `nadir-cook` (library + CLI)

As built in M5.4, M5.6, M5.9, M5.12 and M6.6 (ADR-0031, ADR-0035,
ADR-0038, ADR-0041, ADR-0049): the atlas pipeline, with PNGs, Aseprite
exports and BMFont fonts; sounds; data, its prefabs checked; LDtk
projects' levels; the pack of every output (above, "Pack file"); the
cache; and the CLI.

### Pipelines

| Source | Pipeline | Output |
| :- | :- | :- |
| `*.png` (+ optional `*.sprite.jsonc` sidecar: sheet frames, pivot, trim, points and shapes, written or traced, tile set) | Decode → cut into frames → trim → atlas pack → QOI | Atlas pages `atlas/<group>_<n>.qoi`, tile sets' pages `atlas/<sprite>.tiles.qoi`, and `atlas/<group>.kbj` (where each frame went) |
| `*.json`, an Aseprite export (`aseprite -b in.aseprite --sheet out.png --data out.json --format json-array --list-tags --list-slices`) | Parse frames, tags and slices (above, "Aseprite subset") → its sheet's frames join the atlas group, placed in their canvas, then trimmed; each tag a clip of them, a tag's direction and repeat count expanded to the frames Aseprite plays. `Clips::add_atlas` makes them `Clip`s (ADR-0024, ADR-0035). Each slice becomes a box and a point of its name (ADR-0135) | The sprite's frames, clips, points and shapes in `atlas/<group>.kbj` |
| `*.ldtk` (LDtk 1.5.3 project, and its `.ldtkl` level files) | Read (above, "LDtk subset") → by ADR-0038's conventions (below, "LDtk levels"): tile layers → a level's layers of cells; the IntGrid `Collision` → its grid; tall tiles → its tall sprites; entities → prefab names and field overrides | `levels/<name>.klvl` (below, "Level file"), one a level |
| `audio/**/*.wav` (+ optional `*.sound.jsonc` sidecar: format, rate, loop) | Decode → resample to 48 kHz, or the sidecar's rate → 16 bits → the sound file, or QOA below `audio/music/` or by the sidecar (below, "Sounds") | `audio/<path>.kpcm` (below, "Sound file") or `audio/<path>.qoa` |
| `*.fnt` + pages (BMFont text) | Parse, check the pages, pack each glyph into the atlas group (below, "Font file") | `atlas/<font>.font.kbj` + the sprite's frames in `atlas/<group>.kbj` |
| `data/**/*.jsonc` data (prefabs, particle emitters, UI styles, items, input defaults) | Validate syntax → KBJ; each `data/prefabs/<name>.jsonc` read as a prefab file too (below, "Prefab file"), each below `data/particles/` as an emitter file (below, "Particle emitters"), and each below `data/ui/` as a UI style file (below, "UI styles"); what other values mean is checked at game load, by reflection | `data/<path>.kbj` |
| `data/**/*.csv`, or `*.jsonc`, + `*.schema.jsonc` (tables: hulls, weapons, items) | Read the rows → check each value's type and range, the ids and the references to other tables, by the schemas (below, "Table schemas") → KBJ | `data/<path>.kbj`, a list of records |

A file no pipeline cooks yet is listed once a run, with why, and left
alone. So are, rather than failing the cook, such files' names that are
not asset paths, differ from another only in case, are not UTF-8, or are
symbolic links. Names starting with `.` are left out.

### Sources and names

- What the cook reads, by name: `*.png` images, `*.sprite.jsonc`
  sidecars, folders' `atlas.jsonc`, every `*.json` as an Aseprite export,
  `*.fnt` fonts, `*.ldtk` LDtk projects and `*.ldtkl` their level files
  (never read as exports), every `*.wav` below `audio/` as a sound, and its
  `*.sound.jsonc` sidecar, every `*.csv` below `data/` as a table, every
  `*.schema.jsonc` there as a table's schema, and every other `*.jsonc`
  there as data (sidecars and `atlas.jsonc` there are data too), or as a
  table if it has a schema. Any other file is
  listed, not read: a WAV or a sound's sidecar outside `audio/`, as "a
  sound is cooked only below `audio/`", and a CSV file outside `data/`, as
  "a table is cooked only below `data/`".
- A file the cook reads must have
  an asset path (`AssetPath`: lowercased, then checked) and a name that is
  UTF-8, and not be a symbolic link. No other name in a folder above or
  beside it may equal its own once folded: each character uppercased, then
  lowercased, so that `Σ`, `σ` and `ς` are one, as Windows and macOS see
  them. Each is an error naming the file.
- A file the cook reads must also be a regular file of at most 512 MiB
  (M11.9, ADR-0101). A FIFO (a named pipe), a socket or a device is
  `CookError::Config` before it is opened, as opening a FIFO waits for a
  program to write to it and a device such as `/dev/zero` never ends; a
  larger file is `CookError::Config` before it is read. What was opened
  is checked again, in case something else took the name in between, and
  a file that grows as it is read is refused once it passes 512 MiB. The
  cook reads its own files in `OUT` the same way: the outputs it packs,
  and its cache and the outputs it compares, which it writes over when
  they are not regular files.
- An image's, an export's or a font's folder names its **atlas group**:
  `sprites/hero.png` is in group `sprites`. One directly in the source
  folder is an error.
- An export's sheet (`meta.image`) and a font's pages are matched as asset
  paths beside it, so their case does not matter. Each must be a PNG the
  cook found, with no sidecar of its own, taken by one export or font
  only; it is then not a sprite of its own. A sprite is named by its
  file's path without its extension: an image, an export and a font of
  one name are an error naming both.
- A folder's `atlas.jsonc` can put its images, not its subfolders', in
  another group: `{ "group": "characters" }`. The name must be lowercase
  and make asset paths. Several folders may share a group.
- Two groups' atlas files or tile sets' pages, or the folders they are
  in, that fold alike are an error.
- A group's sprites, its tile sets' pages, and the packing's ties go by
  sprite name, never by the order or the case the files were found in.

### Sidecar `<stem>.sprite.jsonc`

```jsonc
{
  "frames": [12, 20], // a sheet: cells of 12 × 20, row by row; they must divide the image
  "pivot": [6, 20],   // in a frame's untrimmed pixels (default: its bottom center)
  "trim": false,      // keep each frame whole (default: true)
  "points": [         // in a frame's pixels from the pivot, +Y down
    { "name": "hand", "at": [4, -9] },                              // on every frame but those below
    { "name": "hand", "at": [6, -8], "angle": 0.5, "frame": 2 },    // on frame 2, counted from 0
    { "name": "hand", "at": [5, -9], "frame": [3, 4] } ],           // on frames 3 to 4
  "shapes": [
    { "name": "body", "circle": { "at": [0, -8], "radius": 5 } },
    { "name": "reach", "polygon": [[0, -12], [9, -8], [0, -4]], "frame": 2 },
    { "name": "whole", "parts": [ { "polygon": [[-5, 0], [5, 0], [0, -8]] },
                                  { "circle": { "at": [0, -14], "radius": 5 } } ] },
    { "name": "hull", "trace": { "tolerance": 1, "alpha": 128 } } ] // from each frame's pixels
}
{ "tiles": [16, 16] } // a tile set instead: tiles that divide the image; its own page, as it is
```

Sizes are whole numbers of 1 or more. Unknown keys, wrong types, `frames`
with `tiles`, and `trim`, `pivot`, `points` or `shapes` with `tiles`, are
errors. A sheet has at most `max_entries` frames. Source PNGs decode with
any width or height PNG allows: `max_decoded_bytes` bounds them.

A sidecar of an Aseprite export's name (`person.sprite.jsonc` beside
`person.json`) goes with the export, and takes no `frames` or `tiles`: the
frames are the export's. On an export, `"trim": false` keeps the frames as
Aseprite cut them, trimmed by Aseprite if it was asked to. A font takes no
sidecar.

**Points and shapes** (M17.3, ADR-0135), as built in
`tools/cook/src/places.rs`. A point is a place on the art, such as a hand, a
weapon's slot or an engine's flame, with an optional `angle`, in radians
clockwise on screen (0 if not given). A shape is an outline, such as what the
sprite is hit by: one `polygon`, one `circle`, `parts`, a list of 1 to 32 of
them, or a `trace`, which the cook makes from the pixels (below, "Traced
shapes").

- **A polygon** is a list of 3 to 16 points, the corners of a convex outline
  in order, either way round, as `collision.md`'s "Polygons" has it. An
  outline that is not convex is written as `parts`. A circle's `radius` is
  more than 0.
- **Frames:** an entry with a `frame`, one frame or the first and the last of
  several, holds on those. One without holds on every frame that no other
  entry of its name names. Two entries that give one name on one frame are
  an error, and so are two of one name without a `frame`. Points and shapes
  are apart: one name can have both.
- **An Aseprite export's slices** are its points and shapes too. Each gives a
  box, its bounds, and a point, its pivot if it has one and else the box's
  center, with an angle of 0, on the frames that its keys show it. An entry
  of the sidecar takes the place of a slice's point, or its box, of the same
  name, on the frames the entry holds on.
- **Mistakes** name the sidecar and the place, such as
  `shapes[0].parts[1].polygon[2]`, but for those the sidecar alone cannot
  show, which name the image or the export: a `frame` past the sprite's
  last, and a trace that cannot be made.
- **Size:** a list comes to at most `max_entries` points over the sprite's
  frames, a circle or a box counting as one. A shape that other entries
  interrupt is written again after each, so a short sidecar could otherwise
  ask for more than memory holds. The cook counts before it writes.

`fuzz-smoke` has no target for sidecars, as `xtask` may not depend on the
cook. The JSON reader under them has one, and the tests of `places.rs` cover
each error.

**Traced shapes** (M17.4, ADR-0136), as built in `tools/cook/src/trace.rs`.
`{ "name": "hull", "trace": {} }` in `shapes` has the cook make the shape
from each frame's own pixels. It goes by the rules above, so a shape written
for one frame takes the trace's place there, and a trace takes that of a
slice's box.

| Key | What it is | If not given |
| :- | :- | :- |
| `tolerance` | How far the shape may stray from the pixels' outline, in pixels: 0 or more | 1 |
| `alpha` | The least alpha of a solid pixel: a whole number of 1 to 255 | 128 |

The cook makes it in three steps:

1. **Marching squares** walks along the edges between solid pixels and
   empty ones, and decides at each corner, by the pixels around it, whether
   to turn. That gives one loop for each island of solid pixels and one for
   each hole. The outline runs along the pixels' edges, so a square of
   pixels has the four corners an artist sees. Two solid pixels that meet
   only at a corner are joined there by a neck, a quarter of a pixel into
   each empty one, so that a line drawn corner to corner is one island.
2. **Douglas–Peucker simplification** replaces a run of corners with one
   edge if each of them is within the tolerance of it, and else keeps the
   farthest and tries again on each side. An edge that would then touch
   another, or pass over a corner that is kept, is split until it does not,
   so a beam 1 px thick keeps its area at any tolerance.
3. **The split** cuts the outlines into triangles, by the shortest cuts
   first, then takes out each cut that both its ends can do without, the
   longest first (Hertel and Mehlhorn, 1983). A convex part of more than 16
   points is cut into even slices.

What a trace promises:

- Each part is convex, has at most 16 points and passes the check a written
  polygon does. No two overlap, and between them they fill the simplified
  outline, holes left out.
- Each corner of the pixels' outline is within the tolerance of the
  simplified one. A hole that the tolerance flattens to a line is filled,
  with whatever is in it. No other island is dropped, however small.
- The corners are whole numbers of quarter pixels, and only a distance is
  rounded, to an `f64`, to compare it with the tolerance, so every machine
  cooks the same bytes. The parts go by their topmost corners, and frames in
  a row with the same parts share one entry of the atlas file.
- It is part of its atlas group in the incremental cache: the group is
  traced again when one of its files changes, and otherwise skipped.

The cook stops, naming the entry, if a trace:

- needs more than 32 parts (`MAX_SHAPE_PARTS`) on a frame, which the message
  names: raise the `tolerance`, or write the shape as `parts`
- finds an outline of more than 65,536 corners on a frame before it
  simplifies it, a limit that bounds the time a trace takes
- finds no pixel of its `alpha` or more on any frame it holds on, though a
  frame with none has no shape if another frame has one
- cannot be placed from the pivot, one so far away that corners run together
  as `f32`s

The tests of `trace.rs` check squares, L shapes and rings against parts
worked out by hand, and thousands of random masks against the promises above.

### Atlas groups

- **Frames:** an image is one frame, or a sheet's cells row by row. An
  Aseprite export's are its frames, each its `frame` rectangle of the
  sheet placed at `spriteSourceSize` in a cell of `sourceSize`. A font's
  are its glyphs with a pixel above alpha 0, by id, then BMFont's fallback
  glyph, each its rectangle on its page. Each is trimmed to the box of its
  pixels whose alpha is above 0, unless its sidecar says `"trim": false`.
  A frame with no such pixel is empty: it takes no space.
- **Packing:**
  - MaxRects with the best short-side fit (ties: the shortest long side,
    then the topmost, then the leftmost); of two equal free rectangles
    one is kept. Frames are never rotated.
  - Frames go in by height, then width (the largest first), then name and
    index.
  - 2 px padding between frames, and a 1 px edge extrusion around each
    (corners too), which prevents bleeding under filtering and sub-pixel
    camera offsets.
  - Pages are squares of 64, 128, … 4096. If one page holds every frame,
    the smallest that does is used. Otherwise each frame goes into the
    first 4096 page it fits, opening pages as needed, and each page is
    then packed again into the smallest side that holds its frames.
  - A page is a bin 2 px wider than its side, so that a frame's padding
    may fall off its edge: a frame fits if its width and height, with
    their extrusion, are at most 4096. A larger one is an error naming it.
  - A group with frames to pack, but all of them empty, gets one clear
    page of 64.
- **Tile sets:** a page of their own, the image as it is (its own size, at
  most 4096 × 4096), at `atlas/<sprite>.tiles.qoi`, so that its name does
  not move when the group's other pages change. They come after the packed
  pages, by name.
- **Pages** are QOI, RGBA, sRGB. Pixels no frame covers are (0, 0, 0, 0).
- **PNG warning:** once per file that has a color chunk other than `sRGB`
  (`gAMA`, `cHRM`, `iCCP`, `cICP`, `mDCV`, `cLLI`): the cook takes every
  PNG as sRGB.
- **Filters and mipmaps** (planned, M18.7, ADR-0104): a group's sidecar
  will choose its filter (`"filter": "linear"`), so that painted art is
  filtered beside pixel art that stays sharp. A group drawn small will get
  mipmaps (smaller copies of each page), and each region will be padded by
  at least 2^levels pixels, so that the small levels don't bleed into a
  neighbor. M18.7 decides how many levels.

### Normal maps

Not built: M19.3 will build them (ADR-0104; `docs/space-fleet-games.md`,
G14), for `render.md`'s "Lighting". A group's normal maps will be a
second set of pages in its color pages' layout: from `<name>.normal.png`
beside a color image, or generated from the image's alpha channel and
kept in the incremental cache.

### Atlas file `atlas/<group>.kbj` (version 3)

KBJ, its members in this order:

```
{ "version": 3,
  "pages": [ { "path": "atlas/sprites_0.qoi", "w": 128, "h": 128 }, … ],   // packed pages, then tile sets'
  "sprites": [                                                         // by name
    { "name": "sprites/person",          // the image's, export's or font's path without its extension
      "frames": [ { "page": 0, "x": 33, "y": 85, "w": 10, "h": 20,      // its pixels in the page
                    "ox": 1, "oy": 0, "sw": 12, "sh": 20 }, … ],      // their offset in the untrimmed frame, its size
      "pivot": [6.0, 20.0],                                            // floats
      "clips": [ { "name": "stand", "loop": true, "frames": [[0, 100]] },          // an export's tags, by name
                 { "name": "walk", "loop": true,
                   "frames": [[1, 100], [2, 100], [3, 100], [4, 100]] } ],       // [frame, ms]
      "points": [ { "name": "hand", "from": 0, "to": 4,                 // by name, then frame; its frames
                    "at": [4.0, -9.0], "angle": 0.0 } ],                  // px from the pivot; radians
      "shapes": [ { "name": "body", "from": 0, "to": 4, "parts": [        // each part one of:
          { "box": { "at": [0.0, -10.0], "half": [5.0, 9.0] } },          // its center, half its size
          { "circle": { "at": [0.0, -15.0], "radius": 4.0 } },
          { "polygon": [[-5.0, 0.0], [5.0, 0.0], [0.0, -8.0]] } ] } ] },
    { "name": "sprites/tiles",
      "frames": [ { "page": 1, "x": 0, "y": 0, "w": 128, "h": 64, "ox": 0, "oy": 0, "sw": 128, "sh": 64 } ],
      "tiles": [16, 16] } ] }                                          // a tile set: no pivot
```

- A frame's `uv` is its `x, y, w, h` over its page's `w, h`.
- The game reads it with `nadir_codec::atlas::parse` (above, "Atlas file
  reader"), through render's `Atlas` asset (`docs/subsystems/render.md`),
  and the cook reads each one it writes the same way, so that it never
  writes one that reader refuses: a sidecar's pivot past what an `f32`
  holds fails the cook, naming the atlas file. The reader does not check
  that page paths are asset paths, as the game also does: a source path
  near an asset path's 1,024 bytes could still cook to a page the game
  cannot load. The version is the reader's
  `atlas::VERSION`.
- The pivot is in the untrimmed frame's pixels, from (0, 0) at its top-left
  corner to (`sw`, `sh`) at its bottom-right; in the trimmed quad it is
  ((px − ox) / w, (py − oy) / h).
- An empty frame is page 0 at (0, 0), of size 0, with offset 0 and its
  cell's `sw`, `sh`.
- A tile set has one frame: its whole page.
- `clips` is written only for an Aseprite export with tags, after the
  pivot: each tag's clip (above, "Aseprite subset"), each step a frame of
  the sprite and its Aseprite duration. The facade names them
  `<sprite>/<clip>`, as `sprites/person/walk` (`Clips::add_atlas`), and
  each frame's quad is its own trimmed size, with the pivot where the cell
  has it (`ClipFrame::from_atlas`).
- `points` and `shapes` are written only for a sprite that has some, after
  its clips: its sidecar's over its export's slices (above, "Sidecar"), each
  number narrowed to an `f32` as the game holds it. `nadir_render`'s
  `AtlasSprite::point(name, frame)` and `shape(name, frame)` find them, and
  the facade's `Collider::from_atlas` and `Hull::from_atlas` make colliders
  of a shape. Only a slice makes a `box`; a sidecar writes a polygon.
- A font's sprite has the pivot (0, 0): its font file places the glyphs.

### Font file `atlas/<font>.font.kbj` (version 1)

Written by the font's group's job, beside the atlas that holds its glyphs:
`fonts/pixel.fnt` cooks to `atlas/fonts/pixel.font.kbj`. KBJ, its members
in this order:

```
{ "version": 1, "face": "Pixel", "size": 16, "line_height": 18, "base": 14,   // BMFont's info and common
  "atlas": "atlas/fonts.kbj", "sprite": "fonts/pixel",                       // where the glyphs' frames are
  "glyphs": [ { "id": 32, "x": 0, "y": 13, "advance": 4 },                    // by id; no pixels: no frame
              { "id": 65, "frame": 0, "x": 0, "y": 2, "advance": 7 }, … ],   // frame: of the sprite
  "kerning": [ [65, 86, -1], … ],                                             // first, second, amount; sorted
  "fallback": { "frame": 9, "x": 0, "y": 2, "advance": 7 } }                 // what a missing character draws
```

- `x`, `y` are BMFont's offsets of the glyph's rectangle, untrimmed: its
  frame's `ox`, `oy` place the trimmed pixels in it. `advance` is BMFont's
  `xadvance`. Ids are code points.
- A glyph with no pixel above alpha 0 in its rectangle, a space or one of
  size 0, has no frame.
- The fallback is BMFont's glyph of id −1, else `?`; it must have pixels,
  or the cook fails naming the font.
- The cook checks the pages: each a PNG of the font's `scaleW × scaleH`,
  with the glyphs in its alpha (`alphaChnl` 0 or 2, or not given, as
  Hiero writes), and some pixel clear (a page with no alpha channel has
  none). Each error names the `.fnt`.
- The cook reads back each font file it writes with the game's reader
  (above, "Font file reader"), as it does the atlas file, and refuses one
  the reader would (M7.1); render's `Font` asset reads it (M7.2).

### Sounds `audio/<path>.kpcm` and `audio/<path>.qoa`

As built in M6.6 (ADR-0049). Each `.wav` below the source's `audio/` is a
job of its own, `audio/<path without .wav>`, whose inputs are the WAV and
its sidecar, `<stem>.sound.jsonc` beside it, if it has one. Its output has
its path, with the extension of how it is stored: `audio/sfx/step.wav`
cooks to `audio/sfx/step.kpcm`, and `audio/music/field.wav` to
`audio/music/field.qoa`, as a level's `music` names it. The cook owns
`OUT/audio/`.

```jsonc
{
  "format": "qoa",  // "pcm16", the sound file, or "qoa" (default: "qoa" below audio/music/, else "pcm16")
  "rate": 22050,    // the rate to cook it to, 8000 to 384000 (default: 48000, the engine's output's)
  "loop": true      // it loops: resampled as a loop (default: true below audio/music/, else false)
}
```

- **What is cooked:** the WAV's samples (16 or 24 bits, or float of 32;
  mono or stereo; above, "WAV subset"), within 512 MiB as `f32`; then, if
  its rate is not the one to cook to, resampled (above, "Resampler"), as a
  loop where it loops; then each sample made 16 bits (`pcm::to_i16`, so a
  16-bit WAV at 48 kHz cooks to the sound file sample for sample); then
  encoded, and read back with the codec's reader before it is written, as
  the game reads it: a sound, PCM16 or QOA, whole, within half the game's
  limits, as nadir-audio's `Sound` does, which holds its samples as `f32`
  (M6.7, ADR-0050); music, QOA below `audio/music/`, a frame at a time, as
  the game's `Music` plays it. A PCM16 sound below `audio/music/` is a
  sound: `Music` reads only QOA.
- **Why by folder, not by length:** the output's name is its path, which
  code and levels name; one that changed with the sound's length would
  move under them. A sound of 10 s or more kept as PCM16 by default gets a
  warning instead, which suggests QOA, about a fifth the size.
- **Refused, naming the WAV:** a WAV the reader refuses
  (`CookError::Decode`, an 8-bit one among them, as jsfxr writes unless it
  is told otherwise); one of no samples; one of a rate above 384,000 Hz,
  the game's, whatever the sidecar says; one of a rate more than 48 times
  below the one to cook it to (`pcm::MAX_RISE`: below 1,000 Hz, cooked to
  48 kHz), as a short WAV of 1 Hz below `audio/music/`, which the game's
  limit below does not hold, would ask the resampler for 512 MiB and
  minutes (M11.9, ADR-0101); one that resampled would have more
  than `u32::MAX` frames, or take more than 512 MiB as `f32`; a sound, not
  music, whose samples would take the game more than its 256 MiB as `f32`,
  2²⁶ of them, about 11.6 minutes of 48 kHz stereo (`CookError::Config`,
  each checked once the WAV is read, before the resample or the encoder
  allocates); and a sound at another rate than 48 kHz that would take more
  than that once the game's `Sound` converts it to 48 kHz as it loads,
  which it does if the sound's last 2 ms, and 36 frames at least, are
  within −48 dBFS (`CookError::Config`, checked on the samples read back,
  as the game decodes them). These two suggest shortening the sound or
  making it music, which the game decodes as it plays. The cook restates
  the `Sound`'s rule, as it may not depend on nadir-audio. A WAV whose
  name without `.wav` ends in a dot or a space, or whose output's path,
  with `.kpcm` for `.wav`, would be longer than 1024 bytes, is
  `CookError::BadPath`, and a sidecar with no WAV of its name beside it is
  `CookError::Config`, each before anything is written.
- **Warnings:** samples past full scale, which the 16 bits clip, after a
  resample or in a float WAV; a sound that does not loop and whose own last
  frame, the WAV's, is above −48 dBFS, which clicks when it stops (the WAV's,
  as a resample rings past it; the mixer fades a sound in, not at its end:
  ADR-0046); and the long PCM16 sound, above. Nothing changes a sound's
  last samples: a fade would break a loop's seam.

### Sound file `audio/<path>.kpcm` (version 1)

```text
header (16 bytes):
  "KPCM" | version u16 (1) | channels u8 (1 or 2) | reserved u8 (0) |
  sample_rate u32 (1 to 384000) | frames u32 (1 or more)
samples: frames × channels i16, interleaved (left, then right)
```

Little-endian, and exactly `16 + frames × channels × 2` bytes: nothing
follows the samples (above, "Sound file reader and writer"). A sound plays
whole, and loops whole when the game asks: version 1 holds no loop points,
and adding them would be version 2, and a change of `kpcm::Header`.

### Data `data/<path>.kbj`

Each `.jsonc` below the source's `data/` is a job of its own,
`data/<path without .jsonc>`, but for the tables' schemas (below, "Table
schemas", which also says how a table is checked). It is read as JSONC
(UTF-8, duplicate keys refused, `CodecError::Json` naming the line and
column) and written as the same value in KBJ at `data/<path>.kbj`. What the value means is checked
where the game loads it: the button prompts' table, `data/input/prompts.kbj`,
by the facade's `ButtonPrompts` asset, which refuses a table that lacks a
family's label for a button, trigger, or stick, or has a name it does not
know (ADR-0074). A game reads its own files, tables or not, through
nadir-scene's `DataFile` asset (`scene.md`, "Data files", M17.6).

### Table schemas

Built in M17.2 as described here (`tools/cook/src/table.rs`; ADR-0104,
ADR-0134; `docs/space-fleet-games.md`, G17). A weapon that names a
projectile that doesn't exist fails the cook, not the game.

- **A table** is a file below `data/` with a schema beside it,
  `<table>.schema.jsonc`: `data/<path>.csv` (above, "CSV subset"), or
  `data/<path>.jsonc`, a list of objects. Its job, `data/<path>`, checks
  it and writes its records to `data/<path>.kbj`: a list of objects, a
  member for each field that the row has, in the schema's order. So the
  same rows cook to the same bytes from either format, whatever the order
  of the columns or the members.
- **A CSV file must have a schema**, as its cells are only text without
  one. A `.jsonc` file with no schema stays plain data, as above. A
  schema with no table beside it, and a `.csv` and a `.jsonc` of one name,
  are errors. A table cannot be in `data/prefabs/` itself, nor in or below
  `data/particles/` or `data/ui/`, whose files the cook checks as other
  things.

```jsonc
// data/weapons.schema.jsonc, beside data/weapons.csv
{
  "id": "id",   // the field whose values name the rows
  "fields": {
    "id": { "type": "string" },
    "damage": { "type": "integer", "min": 0 },
    "range": { "type": "number", "default": 300 },
    "kind": { "type": "enum", "values": ["energy", "kinetic"] },
    "tags": { "type": "list", "of": { "type": "string" }, "default": [] },
    "projectile": { "type": "reference", "table": "projectiles", "required": false }
  }
}
```

```text
id,damage,kind,projectile,tags
laser,12,energy,,
gun,3,kinetic,slug,"fast, light"
```

A schema has two keys. `fields`, at least one, gives each field by name.
`id` names the field whose values name the rows: a required `string`, no
two rows with the same one. A table without `id` may repeat rows, and
nothing can refer to it. Each field has a `type`:

| `type` | Its other keys | A CSV cell | The value in KBJ |
| :- | :- | :- | :- |
| `number` | `min`, `max`, each in the range | A number as JSON writes one: `-1.5`, `1e3`, not `+5` | An integer or a float, as written |
| `integer` | `min`, `max`, each in the range | A number with no fraction or exponent, within 64 bits | An integer |
| `boolean` | | `true` or `false`, or in capitals, as spreadsheets write them | A boolean |
| `string` | | The cell as it is, spaces too | A string |
| `enum` | `values`: one or more strings | One of them, to the letter | A string |
| `list` | `of`: the type of its items, with that type's keys, and not a list | The items between commas, the spaces around each left out | An array |
| `reference` | `table`: a table's path below `data/`, with no extension | The id of one of its rows, to the letter | A string |

- **A row with no value** for a field, an empty cell or no member, has the
  field's `default`; or, if `required` is `false`, no such member; or else
  it is an error. So a field is required unless its schema says otherwise.
  A column may be left out whole on the same terms. A default is checked
  as a value is, its references too, even if no row takes it.
- **A CSV cell cannot give** an empty string, or an empty list where the
  default is another, or a list of strings that hold commas: a table that
  needs one is written in JSONC.
- **References** are checked once both tables are read, so a table may
  refer to itself, and two to each other.
- **Errors** are `CookError::Config`, naming the file, then the line and
  the column in CSV, or the row, from 1, and the field in JSONC, whose
  values have no lines once read:

  ```text
  `data/weapons.csv`: line 3, column `projectile`: `slug` is not an id of `data/projectiles.csv`
  `data/items.jsonc`: row 2, field `cost`: `-5` is less than the `min`, 0
  ```

  A line is the one a row starts on. A value is quoted as the cell has it,
  cut after 64 characters. The cook stops at the first error.
- **What a schema says** is checked before any job runs, so `--check`
  refuses a wrong one too: a key or a type it does not know, a range whose
  ends are out of order, and a reference to a table that is not there or
  has no `id`. A mistake in a table itself leaves its job stale in a check.
- **The incremental cache** counts as a table's files the table, its
  schema, and the table and schema of each table it refers to. So a table
  is checked again when one it refers to changes, even if it did not
  change itself. The report gives the table the role `data` and the rest
  `sidecar`, so the studio lists each table once, by its own job; a run
  that fails marks the wrong table's own job, not that of a table that
  refers to it.
- **Limits:** those of the CSV and JSON readers. A default is copied into
  each row that takes it, so the cook also refuses, before it makes any
  record, a table whose rows, each with every field at its default, would
  pass `max_decoded_bytes`.
- **The schemas are the cook's alone:** they are not written to the output
  folder or the pack. They need none of the game's types, so the cook
  keeps its place in the dependency matrix. What the values mean is still
  checked where the game loads them, through `DataFile`; a test in the game
  loads every table, as one of the fleet's does (`games/fleet/src/tables.rs`,
  M17.6).
- **No fuzz target reads a schema or checks a table**, as `xtask` may not
  depend on the cook: the readers under them, `json` and `csv`, have
  theirs, and a test in `table.rs` reads 4,000 damaged schemas and 8,000
  damaged tables, none of which may panic.

### Particle emitters

As built in M14.2 (ADR-0122; `render.md`, "Particles"). Each `.jsonc`
below `assets/data/particles/`, at any depth, is an emitter file (above,
"Emitter file reader"): its rate and bursts; ranges of lifetime, speed
and spread; drag and acceleration; size and color over a particle's life
as curves of up to eight keys; the atlas clip; the blend mode; and the
layer. Its job is a data job (above, "Data"): the cook reads it with
`nadir_codec::emitter::read` before it writes it to
`data/particles/<path>.kbj`, and fails on a malformed definition with
`CookError::Decode`, naming its file and, through
`CodecError::Emitter`, its field. The cook does not check that its clip
exists, as an emitter may name a clip the game makes in code. Since
M14.3 the game loads it as the facade's `Emitter` asset, which reloads
while `cargo dev` runs, its pools starting anew (`render.md`,
"Particles").

### UI styles

As built in M15.4 (ADR-0131; `ui.md`, "Styles"). Each `.jsonc` below
`assets/data/ui/`, at any depth, is a UI style file (above, "UI style file
reader"): the font, the frames, the sizes and the colors that a game's
screens and menus are drawn in. Its job is a data job (above, "Data"): the
cook reads it with `nadir_codec::ui_style::read` before it writes it to
`data/ui/<path>.kbj`, and fails on a malformed style with
`CookError::Decode`, naming its file and, through `CodecError::UiStyle`,
its field. The cook does not check that the font, the atlas and the
sprites it names exist, as those are outputs of other jobs: the game does,
as it loads the style.

The game loads it as the facade's `UiTheme` asset, with the font and the
atlas it names (`UiTheme::load_now_in`), and `UiTheme::style` gives the
toolkit's `UiStyle`. Under `dev` the file reloads as the game runs (below,
"Hot reload (dev)"). The sandbox's menus are drawn in
`assets/data/ui/menu.jsonc`, which writes every default out.

### LDtk levels

Each `.ldtk` the cook finds is a job, `ldtk/<its path without .ldtk>`, that
writes each of its levels as a level file (below, "Level file"), by
ADR-0038's conventions. A project whose name without `.ldtk` ends in a dot
or a space, which would make a job's name the cache cannot keep, is an
error. As built in M5.9:

- **Names:** a level is `levels/<its identifier in snake_case>.klvl`
  (`Field` → `levels/field.klvl`, `CaveEntry` → `levels/cave_entry.klvl`):
  an uppercase letter starts a word after a lowercase letter or a digit,
  or before a lowercase letter after an uppercase one. The name must be
  lowercase letters, digits and `_`, and name a file; two levels of one
  name, in one project or two, are an error naming both.
- **Paths** that LDtk writes, a tile set's `relPath` and a level's
  `externalRelPath`, are relative to the project's folder, matched as asset
  paths, and may use `..` only to stay inside the source folder.
- **Level files:** a level saved apart is read from the `.ldtkl` its
  `externalRelPath` names, which must be one the cook found, of that level
  (its `iid`), and saved by no other level. An `.ldtkl` that no project
  saves a level in is an error. A mistake in it is named in it.
- **Tile sets:** those of the layers the cook draws. Each must have an
  image of the project's (not LDtk's own icons), a PNG the cook found and
  cooks as a tile set (a sidecar of `{"tiles": [n, n]}`, `n` its
  `tileGridSize`), of the size the project gives it, with no spacing or
  padding, and at most 65535 tiles. Its atlas is its image's group's, and
  its sprite its image's path without `.png`. Its tiles' `customData` is
  `{"frames": N, "ms": M}`, an animation of N tiles from that one (N of 2
  or more, inside the set, M of 1 to 65535, two animations apart), or
  `{"tall": [C, R]}`, a block of C × R tiles from that one, inside the
  set; any other custom data is an error.
- **Tile layers:** a layer that is shown and has tiles (`gridTiles`, or
  the `autoLayerTiles` of an IntGrid or an auto-layer) is drawn. Layers are
  taken from the bottom of LDtk's list up, and each one with a tile that is
  not tall is a layer of the level file, of sort layer 0, its depth its
  place among them from the bottom (0, 1, …), its origin its offset. A
  drawn layer's opacity is 1, its cells are its tiles' size, and each of
  its tiles is opaque, on a corner of one of its cells, and alone in its
  cell.
- **Tall tiles:** a tile whose custom data is `{"tall": [C, R]}`, the
  top-left tile of its block, is a tall sprite of sort layer 1, not
  flipped, its feet the bottom middle of the block whose bottom-left cell
  is the tile's, with its layer's offset, in pixels: a block an odd number
  of pixels wide is an error. The block's other tiles, placed in a cell,
  are cells as any tile is. Tall sprites go row by row in each layer,
  layer by layer from the bottom.
- **The grid:** the layer `Collision`, an IntGrid with no offset, one a
  level: each cell that is not 0 is solid, in the collision layer
  `"World"`. A level without one has no grid.
- **Entities:** each entity, layer by layer from the bottom, in LDtk's
  order, spawns the prefab of its identifier in snake_case (`BigRock` →
  `big_rock`), which must be a `data/prefabs/<name>.jsonc` the cook found;
  its position is its pivot's, `px`, with its layer's offset.
- **Ids** (M9.7, ADR-0078): an entity's `id` is 2^62 plus the low 62 bits
  of the 64-bit FNV-1a hash of its LDtk instance id, `iid`, a string LDtk
  gives each entity when it is placed and keeps as it is moved or edited.
  So the id stays the same from one cook to the next, and the game's saves
  find the entity by it (`docs/subsystems/scene.md`, "Saves"). One placed
  again, or copied, is another entity, with another iid. Two entities of a
  level with one id are an error naming both: one iid twice (from a hand
  edit), or, about once in 2^63 / n² levels of n entities, two iids that
  hash alike, which another iid for one of them fixes. Never change how the
  id is made: every save of a level's entities holds these ids. Its fields
  named `Component__field`, with more `__` for nested fields, are its
  overrides, `{"Component": {"field": value}}`, components and fields in
  name order. Int, Float, Bool, String, Multilines, FilePath and enum
  fields are written as their values, and one with no value (`null`) is
  left out; any other type, and a field named otherwise, are errors even
  with no value, as are two fields of which one overrides what the other
  does (`Health__max` and `Health__max__x`).
- **Refused too:** a project that saves backups, a simplified export,
  images of its layers or levels, or a Tiled export beside itself, which
  the cook would find among the sources; and a level whose tile layers and
  grid hold more than 2^23 cells together, before any is made, as the
  reader bounds each layer but not their sum. `worldX` and `worldY` are
  not used; a level's own fields are not cooked, with a warning.
- **Errors** name the file, as found, and the member:
  ``levels/field.ldtk`: at `levels[0].layerInstances[3].gridTiles[5].a`:
  a tile's opacity must be 1: the cook draws every tile opaque``. What the
  LDtk reader refuses is its error (above, "LDtk subset"), with the file.
- **Its files** are the project, its level files, the image, sidecar and
  folder's `atlas.jsonc` of each tile set it draws, and the prefab of each
  name its entities spawn, so that an edit to any, or a prefab that goes,
  cooks it again. Each image is read, and decoded, once however many tile
  sets take it.
- **`Counts::Levels`**, a project's levels and their entities, is what the
  job reports; `Counts` became `#[non_exhaustive]` for it in M5.9, a
  break (ADR-0038).

### Level file `levels/<name>.klvl` (version 2)

KBJ, its members in this order (ADR-0038; the entities' ids since version
2, ADR-0078):

```
{ "version": 2,
  "size": [1024, 768],                       // pixels, 1 to 2^24 a side
  "background": [64, 70, 91],                // red, green, blue: 0 to 255
  "assets": ["atlas/sprites.kbj"],           // what it uses, in byte order, no two the same
  "tilesets": [ { "atlas": "atlas/sprites.kbj", "sprite": "sprites/tiles",   // a tile set of an atlas among the assets
                  "columns": 8, "rows": 4,                                   // 1 or more, at most 65535 tiles
                  "animations": [ { "tile": 8, "frames": 4, "ms": 250 } ] } ],  // by first tile, apart; 2+ frames, 1+ ms
  "layers": [ { "tileset": 0, "size": [64, 48], "cell": 16, "origin": [0, 0],  // cells; a cell's pixels, 1 to 4096
                "layer": 0, "depth": 0,                                      // sort layer 0 to 255; a fixed depth
                "cells": [4, 4, 9, …] } ],          // row by row: 0 none, else 1 + tile + 65536 × flip (1 x, 2 y)
  "grid": { "size": [64, 48], "cell": 16, "origin": [0, 0], "layer": "World",   // optional
            "solid": [1, 1, 0, …] },                                          // row by row: 0 or 1
  "tall": [ { "tileset": 0, "tile": 4, "size": [1, 2], "feet": [104, 336], "layer": 1 } ],  // a block from its top-left tile
  "entities": [ { "id": 5794571398270011493,                               // 2^62 to 2^63 - 1, no two the same
                  "prefab": "tree", "position": [392, 112],
                  "overrides": { "Health": { "max": 3 } } } ],              // component names; no null
  "music": "audio/field.qoa", "ambience": "audio/wind.qoa",                 // optional asset paths
  "camera": [0, 0, 1024, 768] }                                             // optional bounds: x, y, w, h
```

- Layers are drawn in their order, the first beneath; a cell that starts
  one of its set's animations is animated (`render::Tile::animated`).
- A tall tile is a sprite of the block (`TileSet::block_uv`), its feet the
  bottom middle of the block.
- Positions are whole pixels that fit an `i32`.
- An entity's id is the one it is saved by: the facade's `load_level`
  gives it as the entity's `SaveId`. The ids from 2^62 up are kept for
  levels' entities; a game's `SaveIds` counter gives out its own from 1,
  so the two never meet.
- The game reads it with `nadir_codec::level::parse` (above, "Level file
  reader"), through nadir-scene's `Level` asset, and the facade's
  `load_level` loads it into the world (`docs/subsystems/scene.md`,
  "Levels"); the cook writes it (above, "LDtk levels"), and reads each it
  writes the same way, so that it never writes one that reader refuses.
  The version is the reader's `level::VERSION`.

### Prefab file `data/prefabs/<name>.kbj`

A prefab's source, `assets/data/prefabs/<name>.jsonc`, cooks to KBJ as any
data file does (above, "Data"):

```
{ "name": "slime",                 // lowercase letters, digits and `_`: its file's stem
  "extends": "enemy_base",         // optional: another prefab
  "components": { "Health": { "current": 12, "max": 12 } } }   // type names; no null
```

The cook reads each prefab directly in `data/prefabs/` with
`nadir_codec::prefab::read` before it writes it, and checks that its name
is its file's stem; a `.jsonc` in a folder below is data, not a prefab. The
game reads it with `nadir_codec::prefab::parse` (above, "Prefab file
reader"); what the values mean, and the chain of bases, nadir-scene checks
(M5.8).

### Incremental cache `OUT/.cache.kbj` (version 1)

```
{ "version": 1, "cooker": "nadir-cook 0.5.0 <fnv1a64 of its executable>", "options": "",
  "jobs": [ { "job": "atlas/sprites",                        // by name
              "inputs": [["sprites/person.png", "<fnv1a64, 16 hex digits>"], …],  // its images, sidecars, atlas.jsonc
              "outputs": [["atlas/sprites.kbj", "…"], …] } ] }                    // by path
```

- Each atlas group is a job, and so is each sound, each data file and each
  LDtk project. A job is skipped
  when its files' hashes, the cooker and the options are the cache's, and
  its outputs are there as written; `--force` skips none. A cook built
  anew cooks everything once. The options string holds the options that
  change output: none yet.
- An atlas job's files are every file it read: its images, its exports
  and their sheets, its fonts and their pages, the sidecars, and its
  folders' `atlas.jsonc`. A sound's are its WAV and its sidecar. A table's
  are the table, its schema, and those of each table it refers to (above,
  "Table schemas"). An LDtk job's are as above, "LDtk levels".
- Each file is read once, so its hash and what is cooked come from the same
  bytes.
- A cache that cannot be read, has another version, or names a path the
  cook would not write (not an asset path as written, or an output not a
  `.qoi` or `.kbj` below `atlas/`, a `.kpcm` or `.qoa` below `audio/`, a
  `.kbj` below `data/`, or a `.klvl` below `levels/`) is not used, with a
  warning.
- Each output is written through a `.tmp` and a rename, then the pack,
  and the cache last, each only when its bytes change, so that a file
  keeps its time of change unless they do; within an atlas job, the
  pages come before the atlas file, which names them, and the fonts'
  files after it (M5.14, ADR-0042). The cook owns `OUT/atlas/`, `OUT/audio/`,
  `OUT/data/` and `OUT/levels/`: every file there that no job wrote is removed; and it
  writes `OUT/game.kpak`, above, over whatever is there. The output folder and the source folder may not hold
  each other. Two outputs of one name, or of names that fold alike, are
  an error.

### Mods

Not built: M21.5 will build it (ADR-0105; `docs/space-fleet-games.md`,
G19). The cook will build a mod's folder into a pack of its own: its art
and sound as the game's are, its Lunite files compiled to check them,
and its manifest read; a script that doesn't compile fails the cook with
its place. A mod's paths follow the cook's rules.

### CLI

- `nadir-cook [--force] [--check | --watch] [--report] SOURCE OUT`: exit
  0, 1 for a failed run, 2 for a command line not understood, or with an
  argument that is not valid Unicode. It prints each job, cooked (an
  atlas group's sprites, pages, clips and fonts; a sound's encoding,
  length and rate, as `PCM16, 0.25 s at 48000 Hz`; a project's levels and
  their entities) or up to date, then the pack's files and size, read
  from its header, and warns on standard error.
- `--check` (M12.2) writes nothing, not even the output folder, and
  prints each job `stale` or `up to date`, as a cook would decide by the
  same cache (above): the library's `check`. It reads every source file,
  and runs the checks a cook runs before its jobs, so it fails where they
  do; a file that only a job's cooking refuses, such as a data file that
  is not JSON, leaves that job stale. It exits 0 whatever it finds stale.
- `--report` (M12.2) writes the cook's report (above, "The cook's
  report") on standard output, and nothing on standard error. A cook that
  fails, which stops at its first error, is followed by a check: its
  records give the other jobs' states, and the first stale job, in the
  cook's order, that reads the file the error names is `failed`. A failure
  in the checks before the jobs fails the check too, so such a run gives
  no jobs.
- `--watch` (M12.2; above, "Hot reload (dev)") cooks again whenever a file
  below `SOURCE` changes, until stopped; it does not go with `--check`.
- `cargo xtask cook [--force]` runs it, built in release mode, on
  `assets/` and `target/cooked/`, then on the studio's fonts; `cargo xtask
  cook --watch [--force]` runs `nadir-cook --watch` on `assets/` and
  `target/cooked/`.

### Determinism

- inputs are sorted
- there are no timestamps
- map iteration uses ordered maps or the deterministic hasher
- the same inputs always produce byte-identical output, and so a
  byte-identical `game.kpak`. Checked by cooking into two folders,
  and an incremental cook against a clean one, in `cargo test -p
  nadir-cook`, and by `cargo xtask cook --force` against the cook before
  it.

### LDtk version

- **LDtk 1.5.3** (ADR-0038), recorded here and in the reader's
  `ldtk::VERSION`, not in `assets/README.md`, which the cook would list as
  a file it skips.
- The reader takes a `jsonVersion` of 1.5.x only; any other is an error
  that names the version to save the project with.

## Limits (runtime defaults, configurable for tools)

| Limit | Default |
| :- | :- |
| Max texture dimension (`max_texture_dimension`) | 8192 |
| Max decoded bytes per asset (`max_decoded_bytes`) | 256 MiB |
| Max JSON/KBJ nesting depth (`max_depth`) | 64 |
| Max string length | 1 MiB |
| Max array or object entries | 1,000,000 |
| Max pack entries (`max_entries`, as for an array) | 1,000,000 |
| Max frames of an Aseprite export's clips together, tiles of an LDtk tile set, or cells of an LDtk layer (`max_entries`) | 1,000,000 |
| Max pages, glyphs (the fallback glyph among them) or kerning pairs of a bitmap font, or `key=value` pairs on one of its lines (`max_entries`) | 1,000,000 |
| Max columns, or rows after the header, of a CSV table (`max_entries`) | 1,000,000 |

`max_decoded_bytes` bounds what the decoders of images, sounds and
compressed streams produce, and the sizes a pack's table of contents, a
pack entry's stored bytes and a save's payload claim. JSON and KBJ count
the tree of values they build against it too (ADR-0100, the user's choice
in M11.8): 32 bytes, a `Value`'s size, for the top value and each item of
an array, 56, a `(String, Value)`'s, for each member of an object, and the
bytes of each string, keys included. The first value past the limit is
refused with `TooLarge`; KBJ counts an array's or object's entries when it
reads their count, before reading them, and its encoder refuses what its
decoder would. A value takes 32 or more times the bytes it is read from in
KBJ, so the tree is the tighter bound on a save: one whose payload is the
whole limit can no longer be read, and the save writer checks the payload's
size and then its values, in the order the reader does. CSV counts its
table in the same way (M17.1): 24 bytes, a `String`'s size, for each cell
and each column's name, 32, a `Row`'s, for each row, and the bytes of their
text; a row's cells are counted before room is made for them. Lists grow by
doubling as they are read, so a tree's buffers may hold as much again in
spare room.

The readers of levels, atlases, saves, LDtk projects and Aseprite exports
reserve room for at most 1,024 items of a list before they check them,
and grow the list as items pass, as KBJ's decoder does (M11.8): reserving
a list of `max_entries` items whole took up to 88 MB for an atlas's
sprites (176 MB for an LDtk level's layers, in the cook) before its first
item was checked. The codec's errors and the settings file's warnings
quote a name or string from a file to its first 64 characters, then `…`,
since one may be 1 MiB long.

The cook raises `max_texture_dimension` for its source PNGs, and
`max_decoded_bytes` to 512 MiB for its WAVs and their resampled samples; a
job of a sound that size holds at most about 1.5 GiB at once: the WAV's
bytes, as the cook reads no file larger than 512 MiB (M11.9, ADR-0101),
its samples and the resampled ones, which take the WAV's samples' place
before the file is encoded.

## Tests

- **Test vectors:**
  - inflate: a hand-built stored block, fixed Huffman, dynamic Huffman, and
    edge cases (empty, max distance, length 258), in `src/inflate.rs`
  - PNG: a small hand-made image per color type, bit depth, interlace mode
    and filter, committed under `crates/codec/tests/png/` with the script
    that made them
  - QOI and QOA: round-trip; QOI byte-exact against hand-computed small
    images; QOA's vectors from a separate port of the reference encoder,
    each decoded sample for sample and encoded byte for byte, and the
    round trip's SNR asserted for seven signals, in
    `crates/codec/tests/qoa/` with the script that wrote them
  - KLZ: hand-assembled streams and the encoder's own, in
    `crates/codec/tests/klz/`; round-trip on random and repetitive data;
    malformed offsets rejected
  - KBJ: hand-computed bytes for every tag and number edge; round-trip of
    random values and the JSON documents
  - WAV: 21 files from a separate RIFF writer, which libsndfile decodes to
    the same samples, in `crates/codec/tests/wav/`
  - The sound file: files assembled field by field, with their samples
    written apart, and each rule broken once, in `crates/codec/tests/kpcm/`
    with the script that wrote them
  - The resampler: tones against themselves, above the new Nyquist
    frequency, a loop's seam, stereo channels kept apart, a constant kept,
    `sin(πx)` at exact values, I₀, and the hash of two resampled signals
    pinned, in `crates/codec/src/pcm.rs`
  - BMFont: hand-written files in each generator's dialect, in
    `crates/codec/tests/bmfont/`
  - CSV: RFC 4180's examples, a game's table and a spreadsheet's export,
    in `crates/codec/tests/csv/`
  - LDtk: projects and level files of LDtk 1.5.3, from its JSON schema, in
    `crates/codec/tests/ldtk/` with the script that wrote them
  - The pack file: packs assembled field by field, each rule broken once,
    in `crates/codec/tests/kpak/` with the script that wrote them
  - The font file: four files as the cook wrote them from BMFonts made for
    the purpose, in `crates/codec/tests/font/` with the script that made
    them
  - JSON: RFC 8259 examples plus the JSONC extensions; deep nesting hits the
    limit and errors, it doesn't overflow the stack
  - The settings file: hand-written files, and the writer's exact text, in
    `crates/codec/tests/settings/`
- **Fuzz targets** (fuzz smoke): every decoder above, the atlas file reader
  (`atlas`, M5.5), the Aseprite reader (`aseprite`, M5.6), the LDtk reader
  (`ldtk`), the level file reader (`level`) and the prefab file reader
  (`prefab`, all three M5.7), the pack file reader (`kpak`, M5.11), the
  sound file reader (`kpcm`, M6.6), the font file reader (`font`, M7.1),
  the save file reader (`ksav`, M9.4), the settings file reader
  (`settings`, M9.3), the emitter file reader (`emitter`, M14.2), the
  UI style file reader (`ui_style`, M15.4) and the CSV reader (`csv`,
  M17.1).
- **Integration:** cook the sandbox assets twice and compare the hashes;
  read every cooked file through `PackSource` and `LooseSource`, and find
  the same bytes (`tools/cook/tests/cook/workspace.rs`, M5.12).
- **The cook** (`tools/cook`): the scan's rules on lists of names made by
  hand, so that names differing only in case are tested on every system,
  and on disk where the file system can hold both; MaxRects over random
  sizes (inside the page, apart); trimming and extrusion pixel by pixel;
  the sidecar's and the cache's errors; and on real folders, the atlas
  file, a group's pages, a cook into two folders byte for byte, an
  incremental cook against a clean one, what each change cooks again,
  stale files removed, and the workspace's `assets/` cooked to its PNGs'
  pixels, cell by cell, into a file the game's reader takes, with the
  person's clips, and its sounds, the sound files sample for sample as
  their WAVs and the tunes QOA that the game's reader takes (M6.8);
  Aseprite exports placed in their canvas, their clips,
  their sidecars and their mistakes; fonts' frames and files, their
  fallbacks and their mistakes; sounds, by their folders and sidecars,
  resampled, as loops, their warnings and their mistakes
  (`tests/cook/sounds.rs`); data files, prefabs, particle emitters
  and UI styles, a malformed emitter or style failing the cook with its
  file and field; tables (`tests/cook/tables.rs`), the same rows in CSV and
  JSONC to the same bytes, a broken reference and each wrong schema
  refused, and a table cooked again when one it refers to changes, with
  each message a schema or a table can give tested beside the code; and
  edits to an export, a font or a page, each cooking
  its group again to what a clean cook writes. LDtk projects made by hand
  (`tests/cook/ldtk.rs`): each layer type, tall and animated tiles,
  entities and their fields, a level saved apart, two cooks byte for byte, an edit to a level file, a tile
  set's image, sidecar or group cooking the level again to what a clean
  cook writes, and each mistake ADR-0038 names refused with its file and
  member. The pack (`tests/cook/pack.rs`): every file the cook wrote, and
  no other, read through `PackSource` as `LooseSource` reads it; outputs
  of one value stored once and KLZ where smaller; a damaged entry named;
  the pack kept as it was by a cook that changes nothing; an empty pack
  for a cook of nothing; and, beside the writer, two paths of one hash
  refused. The sandbox's tests read the cooked field, `levels/field.klvl`,
  and find `games/sandbox/src/map.rs`'s map in it, cell for cell, and its
  prefabs the trees and rocks it makes by hand.
- **`PackSource`** (`crates/assets/src/source.rs`): a pack's files read
  and no others, a damaged one named, each way `open` fails, a pack cut
  short after it was opened, and four threads reading at once.
- **The asset server** (`crates/assets/tests`): loads that never wait for a
  source held shut, order, budgets and turns, panics, scopes. The load
  storm (`storm.rs`) asks for 1,000 images in one frame, and checks that
  each one loads with its own pixels. How long the storm holds a frame up
  is checked by the benchmark `asset_storm_1k`, which fails if the longest
  frame of the median storm spends over 4 ms on assets, the 1,000 calls to
  `load` included: `cargo xtask bench asset_storm` (ADR-0133).
- **Read-ahead** (M11.10): the gate's own tests (`workers.rs`) hold a job
  until a place is given back, let one past while the main thread waits,
  and let a waiting worker go when the pool is dropped. `server.rs` counts
  the decoded values alive: a main thread that finishes nothing holds at
  most `read_ahead()` of them, loads and reloads, and a finish that makes
  one lets one more be read. Waiting for a load queued behind the limit
  (`load_now`, and `finish_all_loads` over two types), and dropping a
  server whose workers wait, each end, or fail after 30 s; an unloaded
  asset's read gives its place back at the next finish.

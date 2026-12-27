# Media cache validation

Endcord checks its own sound and sprite cache bytes before use, not only new downloads. Existing exact sound URLs
remain allowlisted; there is no generic remote sound player. Cached links, reparse points, nonregular files and
oversized files are rejected. On Unix multiply linked files are also rejected. Cache misses use the existing
HTTPS fetch path and atomic writer; malformed cached files are refused without a hidden replacement fetch.
Use the normal cache cleanup controls before retrying.

- MP3: complete MPEG Layer III frame headers and lengths, consistent sample rate/version, bounded ID3 metadata and
  at most 60 seconds. Free-format frames and unrecognized trailing data are rejected.
- WAV: complete RIFF/WAVE chunks with consistent PCM or IEEE float format and data lengths, one or two channels,
  8 to 96 kHz sampling and at most 60 seconds. Compressed WAV formats are rejected.
- Sounds are bounded to 8 MiB. The checks are structural, not a full audio decode. Existing operating-system
  players remain responsible for decoding the accepted sound.
- Oneko: a complete single-frame GIF, at most 1 MiB, with bounded dimensions and exactly decoded LZW pixels.
  The cat requires its expected 256x128 sheet. A new sheet is cached only after validation.
- Profile and badge images: Endcord only supplies an approved HTTPS host and nonempty path to Discord's own verified
  media loader. Signed query strings still work. Endcord does not own those response bytes or image cache, and cannot
  assert their content hashes without a verified response boundary.

No new asset fetches were made during these checks. No independent, authorized reference bytes were available for
the remotely hosted sound and sprite assets, so their content SHA-256 values were not guessed or recorded. The fixed
sender URLs, bounds and structural checks are not equivalent to a cryptographic content pin, or a defense against
a privileged local process replacing a cache file after validation.

Synthetic tests exercise malformed/truncated sound and sprite data, URLs and linked and oversized cache files.
No actual audio was played and no user cache was read or modified. Native Windows playback remains unverified.

#!/usr/bin/env python3
"""Generate Rejive's test audio from testdata/audio/manifest.toml (spec §10.2).

Needs ffmpeg and oggenc (macOS: `brew install ffmpeg vorbis-tools`). Only needed
to regenerate: the output is committed, so CI needs no encoders.

    python3 testdata/generate.py
"""

import math
import shutil
import struct
import subprocess
import sys
import tempfile
import tomllib
import wave
import zlib
from pathlib import Path

AUDIO = Path(__file__).resolve().parent / "audio"
SECONDS = 0.5


def sine(frames, channels, bits, rate):
    """A 1 kHz sine at -6 dBFS."""
    peak = (2 ** (bits - 1) - 1) / 2
    return [
        [round(peak * math.sin(2 * math.pi * 1000 * n / rate)) for _ in range(channels)]
        for n in range(frames)
    ]


def ramp(frames, channels, bits, rate):
    """The manifest's ramp: wrap_b(n * step + c * 2^(b-2))."""
    step = {16: 37, 24: 9473}[bits]
    modulus, half = 2**bits, 2 ** (bits - 1)
    return [
        [((n * step + c * 2 ** (bits - 2)) + half) % modulus - half for c in range(channels)]
        for n in range(frames)
    ]


def write_wav(path, rate, bits, channels, signal):
    frames = int(rate * SECONDS)
    width = bits // 8
    data = bytearray()
    for frame in signal(frames, channels, bits, rate):
        for sample in frame:
            data += sample.to_bytes(width, "little", signed=True)
    with wave.open(str(path), "wb") as w:
        w.setnchannels(channels)
        w.setsampwidth(width)
        w.setframerate(rate)
        w.writeframes(bytes(data))


def write_cover(path):
    """A 16x16 solid PNG, made without any imaging library."""
    width = height = 16
    raw = b"".join(b"\x00" + b"\x3c\x7a\xb8" * width for _ in range(height))

    def chunk(kind, body):
        return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))

    png = b"\x89PNG\r\n\x1a\n"
    png += chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0))
    png += chunk(b"IDAT", zlib.compress(raw))
    png += chunk(b"IEND", b"")
    path.write_bytes(png)


def ffmpeg_tags(common, fixture):
    if fixture["tags"] != "full":
        return ["-map_metadata", "-1"]
    tags = {
        "title": fixture["title"],
        "artist": common["artist"],
        "album_artist": common["album_artist"],
        "album": common["album"],
        "genre": common["genre"],
        "date": str(common["year"]),
        "track": str(fixture["track"]),
        "disc": str(common["disc"]),
    }
    args = []
    for key, value in tags.items():
        args += ["-metadata", f"{key}={value}"]
    return args


def syncsafe(n):
    return bytes([(n >> 21) & 0x7F, (n >> 14) & 0x7F, (n >> 7) & 0x7F, n & 0x7F])


def id3v24(common, fixture):
    """An ID3v2.4 tag with UTF-8 text frames, built by hand."""
    frames = {
        "TIT2": fixture["title"],
        "TPE1": common["artist"],
        "TPE2": common["album_artist"],
        "TALB": common["album"],
        "TCON": common["genre"],
        "TDRC": str(common["year"]),
        "TRCK": str(fixture["track"]),
        "TPOS": str(common["disc"]),
    }
    body = b""
    for frame_id, text in frames.items():
        data = b"\x03" + text.encode("utf-8")
        body += frame_id.encode() + syncsafe(len(data)) + b"\x00\x00" + data
    return b"ID3\x04\x00\x00" + syncsafe(len(body)) + body


def add_wav_id3(path, common, fixture):
    """ffmpeg's WAV muxer ignores -write_id3v2, and RIFF INFO has no album artist
    or disc number, so append the standard `id3 ` chunk ourselves."""
    tag = id3v24(common, fixture)
    chunk = b"id3 " + struct.pack("<I", len(tag)) + tag + (b"\x00" if len(tag) % 2 else b"")
    data = bytearray(path.read_bytes())
    data += chunk
    data[4:8] = struct.pack("<I", len(data) - 8)
    path.write_bytes(bytes(data))


CODECS = {
    "flac": {16: ["-c:a", "flac", "-sample_fmt", "s16"], 24: ["-c:a", "flac", "-sample_fmt", "s32"]},
    "wav": {16: ["-c:a", "pcm_s16le"], 24: ["-c:a", "pcm_s24le"]},
    "aiff": {16: ["-c:a", "pcm_s16be", "-write_id3v2", "1"], 24: ["-c:a", "pcm_s24be", "-write_id3v2", "1"]},
    "alac": {16: ["-c:a", "alac", "-sample_fmt", "s16p"], 24: ["-c:a", "alac", "-sample_fmt", "s32p"]},
    "mp3": {16: ["-c:a", "libmp3lame", "-b:a", "192k", "-id3v2_version", "4"]},
    "aac": {16: ["-c:a", "aac", "-b:a", "192k"]},
}


def encode_ffmpeg(src, cover, dest, common, fixture):
    bits = fixture.get("bit_depth", 16)
    cmd = ["ffmpeg", "-v", "error", "-y", "-i", str(src)]
    if fixture["art"]:
        cmd += ["-i", str(cover), "-map", "0:a", "-map", "1:v", "-c:v", "copy", "-disposition:v", "attached_pic"]
    cmd += CODECS[fixture["format"]][bits]
    if bits == 24:
        cmd += ["-bits_per_raw_sample", "24"]
    cmd += ffmpeg_tags(common, fixture)
    # Bit-exact: no encoder-version tag, so untagged files stay untagged and
    # regenerating gives the same bytes.
    cmd += ["-fflags", "+bitexact", "-flags:a", "+bitexact", str(dest)]
    subprocess.run(cmd, check=True)


def encode_vorbis(src, dest, common, fixture):
    # A fixed serial number, so regenerating gives the same bytes.
    cmd = ["oggenc", "--quiet", "-q", "5", "-s", "1", "-o", str(dest)]
    if fixture["tags"] == "full":
        cmd += [
            "-t", fixture["title"], "-a", common["artist"], "-l", common["album"],
            "-G", common["genre"], "-d", str(common["year"]), "-N", str(fixture["track"]),
            "-c", f"ALBUMARTIST={common['album_artist']}", "-c", f"DISCNUMBER={common['disc']}",
        ]
    subprocess.run(cmd + [str(src)], check=True)


def main():
    for tool in ("ffmpeg", "oggenc"):
        if shutil.which(tool) is None:
            sys.exit(f"{tool} not found: brew install ffmpeg vorbis-tools")
    manifest = tomllib.loads((AUDIO / "manifest.toml").read_text())
    common = manifest["tags"]
    with tempfile.TemporaryDirectory() as tmp:
        tmp = Path(tmp)
        cover = tmp / "cover.png"
        write_cover(cover)
        for fixture in manifest["file"]:
            dest = AUDIO / fixture["path"]
            dest.parent.mkdir(parents=True, exist_ok=True)
            bits = fixture.get("bit_depth", 16)
            src = tmp / "source.wav"
            signal = {"ramp": ramp, "sine": sine}[fixture["signal"]]
            write_wav(src, fixture["sample_rate"], bits, fixture["channels"], signal)
            if fixture["format"] == "vorbis":
                encode_vorbis(src, dest, common, fixture)
            else:
                encode_ffmpeg(src, cover, dest, common, fixture)
                if fixture["format"] == "wav" and fixture["tags"] == "full":
                    add_wav_id3(dest, common, fixture)
            print(f"wrote {fixture['path']}")


if __name__ == "__main__":
    main()

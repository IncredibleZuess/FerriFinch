#!/usr/bin/env bash
# Host experiment. Uses pysstv, sstv, FFmpeg and Codec2's c2enc and c2dec.
set -euo pipefail
if [ "$#" -ne 3 ]; then
    echo "usage: $0 image.png speech.wav new-output-directory" >&2
    exit 2
fi
out=$3
mkdir "$out"
pysstv --mode Robot36 --resize "$1" "$out/tones.wav"
ffmpeg -v error -i "$out/tones.wav" -af apad=pad_dur=1 "$out/padded.wav"
sstv -d "$out/padded.wav" -o "$out/decoded.png"
python "$(dirname "$0")/send.py" "$out/decoded.png"
ffmpeg -v error -i "$2" -t 1 -ar 8000 -ac 1 -f s16le "$out/voice.raw"
c2enc 700C "$out/voice.raw" "$out/voice.c2"
c2dec 700C "$out/voice.c2" "$out/playback.raw"
ffmpeg -v error -f s16le -ar 8000 -ac 1 -i "$out/playback.raw" "$out/playback.wav"
wc -c "$out/voice.c2"

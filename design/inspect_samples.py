"""Read-only baseline for the project's MP3s. Writes only design/samples.json."""
from concurrent.futures import ThreadPoolExecutor
from hashlib import sha256
import json
from pathlib import Path
import re
import subprocess

HERE = Path(__file__).resolve().parent


def probe(path, *args):
    proc = subprocess.run(
        ["ffprobe", "-v", "error", *args, "-of", "json", "-i", str(path)],
        capture_output=True, check=True, timeout=60,
    )
    if proc.stderr:
        raise ValueError(f"{path.name}: {proc.stderr[:150]!r}")
    return json.loads(proc.stdout)


def inspect(path):
    raw = path.read_bytes()
    before = sha256(raw).hexdigest()
    version = f"2.{raw[3]}" if raw.startswith(b"ID3") else None
    fmt = probe(path, "-show_entries", "format=duration:format_tags")["format"]
    tags = fmt.get("tags", {})
    packets = probe(path, "-select_streams", "a:0", "-show_packets",
                    "-show_data_hash", "sha256", "-show_entries", "packet=size,data_hash")["packets"]
    if not packets or before != sha256(path.read_bytes()).hexdigest():
        raise ValueError(f"{path.name}: unstable input or missing audio")
    digest = sha256()
    for packet in packets:
        digest.update(int(packet["size"]).to_bytes(8, "big"))
        digest.update(bytes.fromhex(packet["data_hash"].split(":")[1]))
    track = tags.get("track", "")
    valid = bool(re.fullmatch(r"0*[1-9][0-9]*(/0*[1-9][0-9]*)?", track))
    return dict(file=path.name, sha256=before, id3=version, duration_ms=round(float(fmt["duration"]) * 1000),
                tags={k: tags.get(k) for k in ("title", "artist", "album", "track")},
                track_syntax_ok=valid, packet_count=len(packets), packet_sha256=digest.hexdigest())


if __name__ == "__main__":
    with ThreadPoolExecutor(max_workers=3) as pool:
        data = list(pool.map(inspect, sorted(HERE.parent.glob("*.mp3"))))
    print(f"files={len(data)} invalid_tracks={sum(not t['track_syntax_ok'] for t in data)} "
          f"unique_streams={len({t['packet_sha256'] for t in data})}")
    print(sha256("".join(sorted(t["sha256"] for t in data)).encode()).hexdigest())
    (HERE / "samples.json").write_text(json.dumps(data, indent=2, ensure_ascii=False) + "\n", encoding="utf8")

#!/usr/bin/env python3
# /// script
# requires-python = ">=3.10"
# dependencies = ["pillow>=10.0"]
# ///
"""Minimal fal.ai queue client adapted from Starglade's tools/lib/fal.py.

Supports:
  - google/nano-banana-3
  - google/nano-banana-3/edit
  - google/nano-banana-3/dense-perception
  - google/nano-banana-3/segment

Safety guardrails:
  - Reads FAL_KEY from the environment and NEVER prints, logs, or writes it.
  - Enforces a hard session call cap (default: 10 generations) via BudgetGuard.
  - Limits concurrency to at most 6 in-flight requests.
  - Appends every call to art-src/enemies/fal-log.jsonl for cost auditing.
"""

from __future__ import annotations

import base64
import concurrent.futures
import datetime
import fcntl
from io import BytesIO
import json
import mimetypes
import os
from pathlib import Path
import random
import socket
import threading
import time
import urllib.error
import urllib.parse
import urllib.request

ROOT = Path(__file__).resolve().parents[2]
LOG_PATH = ROOT / "art-src" / "enemies" / "fal-log.jsonl"
QUEUE_BASE = "https://queue.fal.run/"
REST_BASE = "https://rest.alpha.fal.ai"
MAX_IN_FLIGHT = 6
DATA_URI_MAX = 8 * 1024 * 1024
USER_AGENT = "segnale-debole-starglade-pipeline/1.0"

# Verified Starglade ballpark cost per 2K Nano Banana 3 image call.
ESTIMATED_COST_USD_PER_2K = 0.06

_in_flight = threading.BoundedSemaphore(MAX_IN_FLIGHT)
_log_lock = threading.Lock()
_upload_lock = threading.Lock()
_upload_cache: dict[tuple[str, float, int], str] = {}

_LOG_KEYS = (
    "resolution",
    "aspect_ratio",
    "num_images",
    "output_format",
    "background",
    "thinking_level",
    "seed",
    "task",
    "objects",
    "placement",
)


class FalError(Exception):
    def __init__(self, msg: str, status: int | None = None, detail: object = None):
        super().__init__(msg)
        self.status = status
        self.detail = detail


class FalValidationError(FalError):
    """HTTP 4xx from fal (including 422 prompt refusals; do not blindly retry)."""


class FalTimeout(FalError):
    pass


class FalBudgetExceeded(FalError):
    """Raised before submitting when a run would exceed its generation budget."""


class FalBatchError(FalError):
    def __init__(self, msg: str, results: list):
        super().__init__(msg)
        self.results = results


class BudgetGuard:
    """Thread-safe cap on total fal image generations per session."""

    def __init__(self, max_calls: int = 10):
        self.max_calls = max(0, int(max_calls))
        self._used = 0
        self._lock = threading.Lock()

    @property
    def used(self) -> int:
        with self._lock:
            return self._used

    @property
    def remaining(self) -> int:
        with self._lock:
            return max(0, self.max_calls - self._used)

    @property
    def estimated_cost_usd(self) -> float:
        return round(self.used * ESTIMATED_COST_USD_PER_2K, 4)

    def reserve(self, count: int = 1, label: str = "") -> None:
        count = max(1, int(count))
        with self._lock:
            if self._used + count > self.max_calls:
                raise FalBudgetExceeded(
                    f"fal generation budget exceeded ({self._used}+{count} > {self.max_calls})"
                    + (f" at {label}" if label else "")
                    + ". Pass --max-calls only after explicit approval."
                )
            self._used += count


def has_fal_key() -> bool:
    return bool(os.environ.get("FAL_KEY", "").strip())


def _require_key() -> str:
    key = os.environ.get("FAL_KEY", "").strip()
    if not key:
        raise FalError(
            "FAL_KEY is not set in the environment. "
            "Set FAL_KEY before running live fal generations (never commit or print it)."
        )
    return key


def _is_fal_host(url: str) -> bool:
    host = urllib.parse.urlparse(url).hostname or ""
    return host == "fal.run" or host.endswith(".fal.run") or host == "fal.ai" or host.endswith(".fal.ai")


def _http(
    method: str,
    url: str,
    body: object = None,
    headers: dict[str, str] | None = None,
    timeout: int = 60,
    auth: bool = True,
) -> tuple[int, bytes, dict[str, str]]:
    h = {"User-Agent": USER_AGENT, "Accept": "application/json"}
    if auth and _is_fal_host(url):
        h["Authorization"] = "Key " + _require_key()
    if headers:
        h.update(headers)
    data = None
    if body is not None:
        if isinstance(body, (bytes, bytearray)):
            data = bytes(body)
        else:
            data = json.dumps(body).encode("utf-8")
            h.setdefault("Content-Type", "application/json")
    req = urllib.request.Request(url, data=data, method=method, headers=h)
    try:
        with urllib.request.urlopen(req, timeout=timeout) as r:
            return r.status, r.read(), dict(r.headers)
    except urllib.error.HTTPError as e:
        try:
            payload = e.read()
        except Exception:
            payload = b""
        return e.code, payload, dict(e.headers or {})


def _err_text(payload: bytes) -> str:
    try:
        j = json.loads(payload)
    except Exception:
        return payload[:600].decode("utf-8", "replace")
    d = j.get("detail", j) if isinstance(j, dict) else j
    if isinstance(d, list):
        parts = []
        for it in d:
            if isinstance(it, dict):
                loc = ".".join(str(x) for x in it.get("loc", []) if x != "body")
                parts.append((loc + ": " if loc else "") + str(it.get("msg", it)))
            else:
                parts.append(str(it))
        return "; ".join(parts)
    return str(d)[:600]


def _request(
    method: str,
    url: str,
    body: object = None,
    timeout: int = 60,
    retries: int = 4,
    auth: bool = True,
    headers: dict[str, str] | None = None,
    what: str = "request",
) -> tuple[int, bytes, dict[str, str]]:
    delay = 1.5
    last: FalError | None = None
    for attempt in range(retries + 1):
        try:
            st, payload, hdrs = _http(method, url, body, headers=headers, timeout=timeout, auth=auth)
        except (urllib.error.URLError, socket.timeout, ConnectionError, TimeoutError, OSError) as e:
            last = FalError(f"{what}: network error: {e}")
        else:
            if 200 <= st < 300:
                return st, payload, hdrs
            msg = f"{what}: HTTP {st}: {_err_text(payload)}"
            if st == 429 or st >= 500:
                last = FalError(msg, st, payload)
            else:
                raise FalValidationError(msg, st, payload)
        if attempt < retries:
            time.sleep(delay + random.random())
            delay = min(delay * 2, 30.0)
    assert last is not None
    raise last


def _json(method: str, url: str, body: object = None, **kw) -> dict:
    _, payload, _ = _request(method, url, body, **kw)
    try:
        return json.loads(payload) if payload else {}
    except ValueError as e:
        raise FalError(f"bad JSON from {url}: {payload[:200]!r}") from e


def _data_uri(path: Path) -> str:
    mime = mimetypes.guess_type(str(path))[0] or "application/octet-stream"
    return f"data:{mime};base64,{base64.b64encode(path.read_bytes()).decode('ascii')}"


def _storage_upload(path: Path) -> str:
    mime = mimetypes.guess_type(str(path))[0] or "application/octet-stream"
    init = _json(
        "POST",
        REST_BASE + "/storage/upload/initiate?storage_type=fal-cdn-v3",
        {"content_type": mime, "file_name": path.name},
        what="upload initiate",
    )
    _request(
        "PUT",
        init["upload_url"],
        path.read_bytes(),
        auth=False,
        headers={"Content-Type": mime},
        timeout=120,
        what="upload put",
    )
    return init["file_url"]


def upload(path: str | Path, mode: str = "auto") -> str:
    p = Path(path)
    if not p.is_absolute():
        p = (Path.cwd() / p) if (Path.cwd() / p).exists() else (ROOT / p)
    if not p.exists():
        raise FileNotFoundError(str(path))
    size = p.stat().st_size
    if mode == "auto":
        mode = "data" if size <= DATA_URI_MAX else "cdn"
    if mode == "data":
        return _data_uri(p)
    key = (str(p), p.stat().st_mtime, size)
    with _upload_lock:
        if key in _upload_cache:
            return _upload_cache[key]
    url = _storage_upload(p)
    with _upload_lock:
        _upload_cache[key] = url
    return url


def _looks_local(val: object) -> bool:
    if not isinstance(val, str) or val.startswith(("http://", "https://", "data:")):
        return False
    p = Path(val)
    return (p.is_absolute() and p.exists()) or (Path.cwd() / p).exists() or (ROOT / p).exists()


def _resolve_inputs(inp: dict) -> dict:
    out = dict(inp)
    for k, v in inp.items():
        if not (k.endswith("_url") or k.endswith("_urls")):
            continue
        if isinstance(v, str) and _looks_local(v):
            out[k] = upload(v)
        elif isinstance(v, list):
            out[k] = [upload(x) if _looks_local(x) else x for x in v]
    return out


def _short(v: object) -> object:
    if isinstance(v, str):
        if v.startswith("data:"):
            mime = v[5 : v.find(";")] if ";" in v else "?"
            return f"data:{mime}({len(v)}B)"
        return v if len(v) <= 160 else v[:157] + "..."
    if isinstance(v, list):
        return [_short(x) for x in v][:8]
    return v


def _log_entry(
    endpoint: str,
    inp: dict,
    t0: float,
    status: str,
    request_id: str | None = None,
    paths: list[str] | None = None,
    error: Exception | None = None,
    tag: str | None = None,
    num_units: int = 1,
) -> None:
    settings = {k: _short(inp[k]) for k in _LOG_KEYS if k in inp}
    if "prompt" in inp:
        settings["prompt"] = _short(inp["prompt"])
    for k, v in inp.items():
        if k.endswith("_url") or k.endswith("_urls"):
            settings[k] = _short(v)
    entry: dict[str, object] = {
        "time": datetime.datetime.now().astimezone().isoformat(timespec="seconds"),
        "endpoint": endpoint,
        "status": status,
        "seconds": round(time.time() - t0, 1),
        "est_usd": round(num_units * ESTIMATED_COST_USD_PER_2K, 4) if status == "ok" else 0.0,
        "settings": settings,
    }
    if request_id:
        entry["request_id"] = request_id
    if paths:
        rel_paths = []
        for p in paths:
            rp = Path(p).resolve()
            try:
                rel_paths.append(str(rp.relative_to(ROOT)))
            except ValueError:
                rel_paths.append(str(rp))
        entry["out"] = rel_paths
    if error:
        entry["error"] = str(error)[:400]
    if tag:
        entry["tag"] = tag
    LOG_PATH.parent.mkdir(parents=True, exist_ok=True)
    line = json.dumps(entry, ensure_ascii=False) + "\n"
    with _log_lock:
        with open(LOG_PATH, "a", encoding="utf-8") as f:
            fcntl.flock(f, fcntl.LOCK_EX)
            f.write(line)
            fcntl.flock(f, fcntl.LOCK_UN)


def _file_objs(result: dict) -> list[tuple[str, dict]]:
    found: list[tuple[str, dict]] = []

    def is_file(d: object) -> bool:
        return isinstance(d, dict) and isinstance(d.get("url"), str) and d["url"].startswith(("http", "data:"))

    def add(label: str, d: object) -> None:
        if is_file(d):
            found.append((label, d))  # type: ignore[arg-type]
        elif isinstance(d, dict):
            for kk in ("image", "file", "mask"):
                if is_file(d.get(kk)):
                    found.append((label, d[kk]))
                    return

    if isinstance(result.get("images"), list):
        for i, d in enumerate(result["images"]):
            add(f"images{i}", d)
    if isinstance(result.get("layers"), list):
        for i, d in enumerate(result["layers"]):
            add(f"layer{i}", d)
    for k, v in result.items():
        if k in ("images", "layers"):
            continue
        if is_file(v):
            found.append((k, v))
        elif isinstance(v, list):
            for i, d in enumerate(v):
                if is_file(d):
                    found.append((f"{k}{i}", d))
    return found


def _ext_for(fobj: dict, data: bytes) -> str:
    ct = (fobj.get("content_type") or "").lower()
    if data[:8] == b"\x89PNG\r\n\x1a\n":
        return ".png"
    if data[:3] == b"\xff\xd8\xff":
        return ".jpg"
    if data[:4] == b"RIFF" and data[8:12] == b"WEBP":
        return ".webp"
    if "png" in ct:
        return ".png"
    if "jpeg" in ct or "jpg" in ct:
        return ".jpg"
    if "webp" in ct:
        return ".webp"
    ext = os.path.splitext(urllib.parse.urlparse(fobj["url"]).path)[1]
    return ext or ".bin"


def _fetch(url: str) -> bytes:
    if url.startswith("data:"):
        return base64.b64decode(url.split(",", 1)[1])
    _, payload, _ = _request("GET", url, auth=False, timeout=180, what="download")
    return payload


def _download(result: dict, out: str | Path) -> list[str]:
    files = _file_objs(result)
    if not files:
        return []
    out_path = Path(out)
    if not out_path.is_absolute():
        out_path = Path.cwd() / out_path
    img_exts = (".png", ".jpg", ".jpeg", ".webp")
    is_dir = str(out).endswith(os.sep) or out_path.is_dir()
    want_ext = out_path.suffix.lower() if out_path.suffix.lower() in img_exts else None
    stem = out_path.with_suffix("") if want_ext else out_path
    paths: list[str] = []
    for i, (label, fobj) in enumerate(files):
        data = _fetch(fobj["url"])
        ext = _ext_for(fobj, data)
        if is_dir:
            target = out_path / f"{label}{ext}"
        else:
            if len(files) == 1:
                base = str(stem)
            elif label.startswith("images"):
                base = f"{stem}_{i}"
            else:
                base = f"{stem}_{label}"
            target = Path(base + (want_ext or ext))
        target.parent.mkdir(parents=True, exist_ok=True)
        if want_ext and want_ext != ext and not (want_ext in (".jpg", ".jpeg") and ext == ".jpg"):
            from PIL import Image

            im = Image.open(BytesIO(data))
            if want_ext in (".jpg", ".jpeg") and im.mode in ("RGBA", "LA", "P"):
                im = im.convert("RGB")
            im.save(target)
        else:
            target.write_bytes(data)
        paths.append(str(target))
    return paths


def submit(endpoint: str, inp: dict) -> dict:
    h = _json("POST", QUEUE_BASE + endpoint.strip("/"), inp, timeout=120, what="submit " + endpoint)
    if "status_url" not in h:
        rid = h.get("request_id")
        base = QUEUE_BASE + "/".join(endpoint.strip("/").split("/")[:2]) + "/requests/" + str(rid)
        h.setdefault("status_url", base + "/status")
        h.setdefault("response_url", base)
        h.setdefault("cancel_url", base + "/cancel")
    return h


def wait(handle: dict, timeout: int = 600, poll: float = 1.0, endpoint: str = "") -> dict:
    t0 = time.time()
    p = poll
    while True:
        st = _json("GET", handle["status_url"], timeout=60, what="status " + endpoint)
        s = st.get("status")
        if s == "COMPLETED":
            if st.get("error"):
                raise FalError(f"{endpoint} failed: {st.get('error')}", detail=st)
            break
        if time.time() - t0 > timeout:
            try:
                _request("PUT", handle["cancel_url"], timeout=30, retries=1, what="cancel")
            except FalError:
                pass
            raise FalTimeout(f"{endpoint}: no result after {timeout}s (last status {s})")
        time.sleep(p)
        p = min(p * 1.25, 4.0)
    return _json("GET", handle["response_url"], timeout=120, retries=3, what="result " + endpoint)


def run(
    endpoint: str,
    inp: dict,
    out: str | Path | None = None,
    timeout: int = 600,
    resubmit: int = 1,
    tag: str | None = None,
    budget: BudgetGuard | None = None,
) -> dict:
    _require_key()
    units = max(1, int(inp.get("num_images", 1)))
    if budget is not None:
        budget.reserve(units, label=tag or endpoint)
    resolved = _resolve_inputs(inp)
    attempt = 0
    with _in_flight:
        while True:
            t0 = time.time()
            rid = None
            try:
                h = submit(endpoint, resolved)
                rid = h.get("request_id")
                res = wait(h, timeout=timeout, endpoint=endpoint)
                paths = _download(res, out) if out else []
                if out:
                    res["_paths"] = paths
                _log_entry(endpoint, resolved, t0, "ok", rid, paths, tag=tag, num_units=units)
                return res
            except FalValidationError as e:
                _log_entry(endpoint, resolved, t0, "invalid", rid, error=e, tag=tag, num_units=0)
                raise
            except FalError as e:
                _log_entry(endpoint, resolved, t0, "error", rid, error=e, tag=tag, num_units=0)
                attempt += 1
                if attempt > resubmit or (isinstance(e, FalTimeout) and attempt > 1):
                    raise
                time.sleep(2.0 + random.random() * 2.0)


def run_many(
    jobs: list[dict],
    concurrency: int = 4,
    budget: BudgetGuard | None = None,
) -> list[dict]:
    if not jobs:
        return []
    _require_key()
    n = min(max(1, int(concurrency)), MAX_IN_FLIGHT)
    results: list[object] = [None] * len(jobs)
    errors: list[tuple[int, Exception]] = []

    def _exec(idx: int, job: dict) -> tuple[int, dict]:
        return idx, run(
            job["endpoint"],
            job["input"],
            out=job.get("out"),
            timeout=job.get("timeout", 600),
            tag=job.get("tag"),
            budget=budget,
        )

    with concurrent.futures.ThreadPoolExecutor(max_workers=n) as pool:
        futs = [pool.submit(_exec, i, j) for i, j in enumerate(jobs)]
        for fut in concurrent.futures.as_completed(futs):
            try:
                idx, res = fut.result()
                results[idx] = res
            except Exception as e:
                errors.append((len(errors), e))
    if errors:
        raise FalBatchError(f"{len(errors)}/{len(jobs)} fal jobs failed: {errors[0][1]}", results)
    return results  # type: ignore[return-value]

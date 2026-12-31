import hashlib
import json
from pathlib import Path
import subprocess
import time
from urllib.error import URLError
from urllib.parse import urlencode
from urllib.request import Request, urlopen
from uuid import uuid4

BASE = "http://127.0.0.1:8080/v1"
token = None

def request(path, data=None, mime="application/json", binary=False):
    if isinstance(data, dict):
        data = json.dumps(data).encode()
    headers = {"Content-Type": mime}
    if token:
        headers["Authorization"] = "Bearer " + token
    with urlopen(Request(BASE + path, data, headers), timeout=70) as response:
        return response.read() if binary else json.load(response)

def review(name):
    data = Path(name).read_bytes()
    boundary = uuid4().hex
    form = (f'--{boundary}\r\nContent-Disposition: form-data; name="file"; '
            f'filename="{name}"\r\nContent-Type: application/octet-stream\r\n\r\n').encode()
    form += data + f"\r\n--{boundary}--\r\n".encode()
    entry = request("/files", form, "multipart/form-data; boundary=" + boundary)
    key = dict(kind="upload", id=entry["id"], sha256=hashlib.sha256(data).hexdigest())
    result = request("/file-checks", key)
    assert result["sha256"] == key["sha256"]
    assert request("/file-checks/download?" + urlencode(key), binary=True) == data
    out = result["output"]
    if name.startswith("result.") and name != "result.html":
        issues = [out["findings"]] + [p["findings"] for p in out["pages"]]
        assert result["state"] == "checked", (name, issues)
    else:
        assert result["state"] == "review", name
    return out

with subprocess.Popen(["/usr/local/bin/api"]) as api:
    try:
        for _ in range(120):
            if api.poll() is not None:
                raise RuntimeError("API startup failed")
            try:
                request("/setup/status")
                break
            except URLError:
                time.sleep(.1)
        else:
            raise RuntimeError("API startup timed out")

        password = str(uuid4())
        username = request("/auth/password/setup", dict(password=password))["username"]
        token = request("/auth/login", dict(username=username, password=password))["token"]
        assert review("result.csv")["tables"][0]["count"] == 5
        assert review("result.xlsx")["tables"][0]["totals"][1] == "5"
        assert "合计" in str(review("stale.xlsx")["findings"])
        assert review("result.md")["text"].startswith("# Delivery")
        web = review("result.html")
        assert "外部资源已隔离" in web["findings"]
        html = web["html"]
        assert "<svg" in html and "external.invalid" not in html and "script" not in html
        print("PASS: CSV, Excel totals, stale formula, Markdown, isolated HTML and original bytes")

        for ext, count in (("pdf", 2), ("docx", 2), ("pptx", 1)):
            pages = review("result." + ext)["pages"]
            assert len(pages) == count and all(p["image"] and p["text"] for p in pages)
        assert "超出" in str(review("overflow.pptx")["pages"][0]["findings"])
        assert "空白页" in review("blank.pdf")["pages"][0]["findings"]
        print("PASS: PDF, Word, slides, overflow and blank page")

        pages = review("raster.pdf")["pages"]
        assert [p["number"] for p in pages] == [1, 2]
        assert "monthly report" in pages[0]["text"].lower() and "502" in pages[1]["text"]
        assert all(0 <= p["ocr_confidence"] <= 100 for p in pages)
        print("PASS: scanned pages and OCR confidence", [p["ocr_confidence"] for p in pages])
    finally:
        api.terminate()

#!/usr/bin/env python3
"""Writes app/src/main/assets/licenses.txt: the licences of everything in the
APK. Run it after a dependency changes: `python3 android/licenses.py`.

Lines that start with "# " are headings in the app.
"""
import json
import re
import subprocess
import urllib.request
from pathlib import Path

HERE = Path(__file__).parent
TARGET = "aarch64-linux-android"
ONNX = "https://raw.githubusercontent.com/microsoft/onnxruntime/v1.24.2"
APACHE = (HERE / "../src-tauri/vendor/tinyasr/LICENSE").read_text()
LUCIDE = "https://raw.githubusercontent.com/lucide-icons/lucide/0.562.0/LICENSE"


def fetch(url):
    with urllib.request.urlopen(url, timeout=30) as reply:
        return reply.read().decode("utf-8", "replace")


def crates():
    """The Rust crates that end up in the app, without build tools."""
    tree = subprocess.run(
        ["cargo", "tree", "--locked", "--target", TARGET, "-e", "normal,no-proc-macro",
         "--prefix", "none", "-f", "{p}"],
        cwd=HERE / "engine", check=True, capture_output=True, text=True,
    ).stdout
    used = {tuple(line.split()[:2]) for line in tree.splitlines() if line}
    meta = json.loads(subprocess.run(
        ["cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", TARGET],
        cwd=HERE / "engine", check=True, capture_output=True, text=True,
    ).stdout)
    for package in sorted(meta["packages"], key=lambda p: p["name"]):
        if (package["name"], "v" + package["version"]) in used and package["source"]:
            yield package["name"], package["version"], package["license"], Path(package["manifest_path"]).parent


def owners(text):
    """The lines that say whose it is, without Apache's template."""
    found = re.findall(r"^\W*(Copyright .*)$", text, re.M | re.I)
    return [re.sub(r"\s+", " ", line).strip(' ",;') for line in found
            if "yyyy" not in line and "owner" not in line.lower() and "notice" not in line.lower()
            and "license" not in line.lower()
            and "itself" not in line]


def tidy(text):
    """One paragraph a line, so the app can wrap it; short lines stay lines."""
    text = text.replace("\r", "").replace("\t", " ").replace("\u000c", "")
    text = re.sub(r"^[ ]*[-_=*]{5,}[ ]*$", "", text, flags=re.M)
    text = re.sub(r"^#+\s*|^[ ]+|[ ]+$", "", text, flags=re.M)
    lines = []
    wrapped = False
    for line in text.split("\n"):
        if wrapped and line and not re.match(r"(?i)copyright|[-*•] |\(?[a-z0-9]{1,3}[.)] ", line):
            lines[-1] += " " + line
        else:
            lines.append(line)
        # Longer lines were already one paragraph each.
        wrapped = 55 <= len(line) <= 100
    return re.sub(r"\n{3,}", "\n\n", "\n".join(lines)).strip()


MIT = """Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the "Software"), to deal in the Software without restriction, including without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE."""

mit = [
    "Fısıltı: Copyright (c) 2025 CJ Pais (Handy, the original work); Copyright (c) 2026 Ümit Altıntaş",
    "transcribe-rs: Copyright (c) 2025 CJ Pais",
    "Silero VAD: Copyright (c) 2020-present Silero Team",
    "ONNX Runtime 1.24.2: Copyright (c) Microsoft Corporation",
]
apache = [
    "TinyASR, engine and Turkish model (Telegram): github.com/dkaraush/tinyasr, "
    "huggingface.co/TelegramMessenger/TinyASR. The engine is changed.",
    "AndroidX, Jetpack Compose and Material 3: Copyright The Android Open Source Project",
    "Turkish and English word lists of the Android keyboard: Copyright The Android Open Source Project. "
    "Merged with other sources.",
    "Kotlin and kotlinx.coroutines: Copyright JetBrains s.r.o. and contributors",
    "Guava ListenableFuture: Copyright The Guava Authors",
    "JSpecify annotations: Copyright The JSpecify Authors",
    "libc++, of the LLVM project, under the Apache License v2.0 with LLVM Exceptions",
]
for name, version, terms, folder in crates():
    files = [f for f in folder.iterdir() if re.match(r"(?i)(licen[sc]e|copying|copyright)", f.name) and f.is_file()]
    texts = {f.name: f.read_text(errors="replace") for f in files}
    own = [t for t in texts.values() if "Permission is hereby granted, free of charge" in t]
    if "MIT" in terms:
        lines = [line for t in own for line in owners(t)]
        mit.append(f"{name} {version}: " + ("; ".join(dict.fromkeys(lines)) or f"Copyright the {name} authors"))
    elif "Apache-2.0" in terms:
        apache.append(f"{name} {version}")
    else:
        raise SystemExit(f"{name}: what to do with {terms}?")

regex = next(folder for name, _, _, folder in crates() if name == "regex-syntax")
unicode = next(regex.rglob("LICENSE-UNICODE")).read_text()

parts = [
    ("Data", "\n".join([
        "Sentences from tatoeba.org, CC BY 2.0 (creativecommons.org/licenses/by/2.0). "
        "Only counts of words and pairs of words are in the app.",
        "Counts of words from FineWeb-2 (huggingface.co/datasets/HuggingFaceFW/fineweb-2), "
        "ODC-BY 1.0 (opendatacommons.org/licenses/by/1-0).",
        "Turkish words from Mozilla Common Voice, CC0 1.0.",
        "Given names from Wikidata, CC0 1.0.",
    ])),
    ("Optional download", "mihu Turkish STT (huggingface.co/mihuai/turkish-stt-66m-v2) is not part of the app. "
     "Its licence is downloaded next to it. Powered by mihu."),
    ("MIT License", "\n".join(mit) + "\n\n" + tidy(MIT)),
    ("Apache License 2.0", "\n".join(apache) + "\n\n" + tidy(APACHE)),
    ("LLVM Exceptions to the Apache 2.0 License",
     "As an exception, if, as a result of your compiling your source code, portions of this Software are embedded "
     "into an Object form of such source code, you may redistribute such embedded portions in such Object form "
     "without complying with the conditions of Sections 4(a), 4(b) and 4(d) of the License.\n\nIn addition, if you "
     "combine or link compiled forms of this Software with software that is licensed under the GPLv2 (\"Combined "
     "Software\") and if a court of competent jurisdiction determines that the patent provision (Section 3), the "
     "indemnity provision (Section 9) or other Section of the License conflicts with the conditions of the GPLv2, "
     "you may retroactively and prospectively choose to deem waived or otherwise exclude such Section(s) of the "
     "License, but only in their entirety and only with respect to the Combined Software."),
    ("Lucide icons", tidy(fetch(LUCIDE))),
    ("Unicode data in regex-syntax", tidy(unicode)),
    ("ONNX Runtime: third party notices", tidy(fetch(f"{ONNX}/ThirdPartyNotices.txt"))),
]


out = HERE / "app/src/main/assets/licenses.txt"
out.parent.mkdir(exist_ok=True)
out.write_text("\n\n".join(f"# {title}\n\n{text}" for title, text in parts) + "\n")
print(f"{out}: {out.stat().st_size // 1024} KB, {len(mit)} MIT, {len(apache)} Apache")

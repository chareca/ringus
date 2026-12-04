"""Replaces Google magika, which markitdown uses to find the type of a file. The real package is an AI model:
it adds 90 MB, and on Windows it needs a C++ runtime that the user must install."""

import mimetypes
import sys
from pathlib import Path
from types import SimpleNamespace
from zipfile import ZipFile


def find_type(stream):
    head = stream.read(8192)
    if b"%PDF-" in head[:1024]:
        return "pdf"
    if head.startswith(b"PK\x03\x04"):
        names = ZipFile(stream).namelist()
        folders = {"word": "docx", "xl": "xlsx", "ppt": "pptx"}
        return next((folders[top] for name in names if (top := name.split("/")[0]) in folders), "epub")
    if b"\0" in head:
        return ""  # An old Excel file or an Outlook file: the name of the file shows the type.
    text = head.removeprefix(b"\xef\xbb\xbf").lstrip()
    return Path(sys.argv[1]).suffix[1:] or ("html" if text.startswith(b"<") else "csv")


class Magika:
    def identify_stream(self, stream):
        kind = find_type(stream)
        output = SimpleNamespace(
            label=kind or "unknown",
            is_text=kind not in ("pdf", "docx", "xlsx", "pptx", "epub"),
            mime_type=mimetypes.guess_type(f"file.{kind}")[0],
            extensions=[kind],
        )
        return SimpleNamespace(status="ok", prediction=SimpleNamespace(output=output))

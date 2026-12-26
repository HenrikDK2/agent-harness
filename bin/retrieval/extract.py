"""Offline extraction. Coordinates refer to the saved text rendition."""
from io import BytesIO
import re
import subprocess
from xml.etree import ElementTree as ET
from zipfile import ZipFile

MAX = 8_000_000


def markup(data: bytes) -> ET.Element:
    if b"<!ENTITY" in data.upper() or b"\0" in data:
        raise ValueError("unsupported XML encoding or entity")
    return ET.fromstring(data)


def _read_bounded(stream, limit: int) -> bytes:
    buf = bytearray()
    while True:
        chunk = stream.read(min(65536, limit + 1 - len(buf)))
        if not chunk:
            return bytes(buf)
        buf.extend(chunk)
        if len(buf) > limit:
            raise ValueError("expanded size limit")


def _walk_blocks(node: ET.Element, parts: list[str]) -> None:
    tag = node.tag.split("}")[-1]
    if tag == "p" or re.fullmatch("h[1-6]", tag):
        text = "".join(node.itertext()).strip()
        heading = next((v for child in node if child.tag.endswith("}pPr")
                        for style in child if style.tag.endswith("}pStyle")
                        for v in style.attrib.values() if v.startswith("Heading")), "")
        parts.append(("## " if heading or tag.startswith("h") else "") + text)
        return
    for child in node:
        _walk_blocks(child, parts)


def extract(data: bytes, lang: str) -> tuple[str,str]:
    pages: list[tuple[str,str]] = []
    gaps: list[str] = []
    try:
        if lang=="pdf":
            with subprocess.Popen(["pdftotext","-enc","UTF-8","-","-"],
                                  stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.PIPE) as proc:
                try:
                    stdout,stderr = proc.communicate(input=data,timeout=10)
                except subprocess.TimeoutExpired:
                    proc.kill()
                    proc.wait()
                    raise
                if proc.returncode:
                    raise subprocess.CalledProcessError(proc.returncode,proc.args,stdout,stderr)
                if len(stdout)>MAX:
                    raise ValueError("expanded size limit")
                for i,body in enumerate(stdout.decode(errors="replace").removesuffix("\f").split("\f"),1):
                    pages.append((f"Page {i}",body))
                if stderr:
                    gaps.append("PDF diagnostics")
        else:
            with ZipFile(BytesIO(data)) as archive:
                if sum(f.file_size for f in archive.infolist())>MAX:
                    raise ValueError("expanded size limit")
                pattern = {"docx":r"word/document\.xml","pptx":r"ppt/slides/slide\d+\.xml",
                           "epub":r".*\.x?html?"}[lang]
                names = [n for n in archive.namelist() if re.fullmatch(pattern,n,re.I)]
                if lang=="pptx":
                    names.sort(key=lambda n: (len(d := re.findall(r"\d+", n)[-1].lstrip("0")), d))
                remaining = MAX
                for name in names:
                    try:
                        with archive.open(name) as member:
                            raw = _read_bounded(member,remaining)
                        remaining -= len(raw)
                        root = markup(raw)
                        parts: list[str] = []
                        _walk_blocks(root,parts)
                        pages.append((name,"\n".join(parts)))
                    except ValueError as err:
                        if "expanded size limit" in str(err):
                            raise
                        gaps.append(name)
                    except Exception:  # a damaged member raises zlib, lzma, EOF and other errors
                        gaps.append(name)
    except Exception as error:  # one damaged document must never stop the index
        return "",f"unsupported extraction: {str(error)[:120]}"
    gaps.extend(name for name,body in pages if not body.strip())
    text = "\n".join(f"# {name}\n{body.strip() or '[no text; OCR required]'}" for name,body in pages)
    if not pages or len(text.encode())>MAX:
        return "","unsupported or empty rendition"
    return text,"text extraction only; partial (images/layout excluded)"+("; missing: "+", ".join(gaps) if gaps else "")

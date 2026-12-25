"""Recognize only the requested region, without saving screenshots or recognized text."""
import ctypes as c
from ctypes.util import find_library
import io
import shutil
import subprocess

from PIL import ImageOps


def read(image):
    gray = ImageOps.invert(image.convert("L")).resize((image.width * 2, image.height * 2))
    if shutil.which("tesseract"):
        buffer = io.BytesIO()
        gray.save(buffer, "PNG")
        return subprocess.check_output(
            ["tesseract", "stdin", "stdout", "-l", "eng", "--psm", "6"],
            input=buffer.getvalue(), stderr=subprocess.DEVNULL,
        ).decode()
    library = find_library("tesseract")
    if not library:
        raise RuntimeError("Install Tesseract and its English language data")
    api = c.CDLL(library)
    ptr = c.c_void_p
    api.TessBaseAPICreate.restype = ptr
    api.TessBaseAPIInit3.argtypes = [ptr, c.c_char_p, c.c_char_p]
    api.TessBaseAPISetPageSegMode.argtypes = [ptr, c.c_int]
    api.TessBaseAPISetImage.argtypes = [ptr, c.c_char_p, c.c_int, c.c_int, c.c_int, c.c_int]
    api.TessBaseAPIGetUTF8Text.argtypes = [ptr]
    api.TessBaseAPIGetUTF8Text.restype = ptr
    api.TessDeleteText.argtypes = [ptr]
    api.TessBaseAPIDelete.argtypes = [ptr]
    handle = api.TessBaseAPICreate()
    if not handle:
        raise RuntimeError("Tesseract allocation failed")
    try:
        if api.TessBaseAPIInit3(handle, None, b"eng"):
            raise RuntimeError("Tesseract English data unavailable")
        api.TessBaseAPISetPageSegMode(handle, 6)
        pixels = gray.tobytes()
        api.TessBaseAPISetImage(handle, pixels, gray.width, gray.height, 1, gray.width)
        result = api.TessBaseAPIGetUTF8Text(handle)
        if not result:
            raise RuntimeError("Tesseract could not read the test region")
        try:
            return c.string_at(result).decode()
        finally:
            api.TessDeleteText(result)
    finally:
        api.TessBaseAPIDelete(handle)
